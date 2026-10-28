# Vorssaint Günlük araçlar: Ubikit Aşama 6 için davranış şartnamesi

Kaynak: `/home/furkan/claude-projects-new/vorssaint-ref`. Yol önekleri: `V/` = `Sources/Vorssaint/`, `T/` = `Tests/`.
Satır numaraları bu dosyalara aittir. Alıntılanan dizeler `enUS` olanlardır; Türkçe karşılıkları Vorssaint'te zaten var
(bkz. bölüm 10). Bu belge `vorssaint-clipboard-files.md` biçimini izler (istenen `vorssaint-windows.md` depoda yok).

Kapsam: yol haritası Aşama 6 "Günlük araçlar" (`docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md:70`), Dynamic
Island hariç (karar 2026-10-13, aynı dosya :76; Island Aşama 10). Katalogdaki (`crates/ubikit-core/src/catalog.rs`)
Aşama 6 girdileri **tam olarak yedi** tanedir; hepsi `phase: 6`, `implemented: false`:

| Ubikit id (catalog.rs satırı) | Vorssaint id | Katalog adı | side | panel_tab |
|---|---|---|---|---|
| `quick_launcher` (:669) | `quickLauncher` | Quick Panel | SHELL | Tools |
| `quick_toggles` (:681) | `quickToggles` | Quick Toggles | BOTH | Controls |
| `cleaning_mode` (:717) | `cleaningMode` | Cleaning Mode | SHELL | Tools |
| `radial_menu` (:813) | `radialMenu` | Radial Menu | SHELL | – |
| `scratchpad` (:825) | `scratchpad` | Scratchpad | BOTH | Tools |
| `command_bar` (:837) | `commandBar` | Command Bar | SHELL | – |
| `wallpaper` (:861) | `wallpaper` | Wallpaper | DAEMON | – |

Grup: `tools` (`V/Core/FeatureCatalog.swift:29-31, 116-118`). Hepsi enerji sınıfı `IDLE`, izin `NO_PERM`.

## 0. Öne çıkan bulgular (önce bunu okuyun)

1. **Hiçbiri boşta iş yapmaz.** Yedi özelliğin tamamı "kısayol + kapalıyken hiçbir izleyici yok" desenindedir: panel açıkken
   olay monitörleri kurulur, kapanınca sökülür (`QuickLauncherService.swift:432-480`, `ScratchpadService.swift:556-620`,
   `CommandBarService.swift:3398`, `RadialMenuService.swift:8-13`). Ubikit'te hepsi `IDLE` kalabilir.
2. **Duvar kağıdı döndürmez (rotation yok).** Vorssaint `wallpaper` yalnızca "Sistem Ayarları'nı açmadan sabit bir duvar
   kağıdı seç" galerisidir (`V/Core/WallpaperStrings.swift:59`); zamanlayıcı/karıştırma yok. Ubikit katalog açıklaması
   ("Change and **rotate** desktop wallpapers.", catalog.rs:870) Vorssaint'ten fazlasını vaat ediyor. Üstelik GNOME
   döndürmeyi **yerleşik** yapar: Ubuntu 24.04 `/usr/share/backgrounds/contest/noble.xml` slayt gösterisini Ayarlar'da
   sunuyor (yerelde doğrulandı). Ayrıca `wallpaper` Vorssaint'te **varsayılan kurulu değil** (`FeatureCatalog.swift:469-484`).
3. **Hızlı ayarların yarısı GNOME 46'da zaten var.** Vorssaint'in 10 eyleminden Karanlık mod, Klavye ışığı, Mikrofon
   (Ubikit Aşama 1'de var), Ekranı kilitle zaten GNOME Hızlı Ayarlar'da/sistem satırında. Kalan değerli olanlar: Çöpü
   boşalt, Tüm diskleri çıkar, Gizli dosyalar, Masaüstü simgeleri, Ekranı kapat. **Ubuntu'ya özgü tuzak**: GNOME'un
   "Koyu Stil" düğmesi Ubuntu yamasıyla `gtk-theme`/`icon-theme`'yı da `Yaru`↔`Yaru-dark` yapar
   (`/org/gnome/shell/ui/status/darkMode.js` `_setYaruSettings`, yerelde çıkarıldı); Ubikit yalnızca `color-scheme` yazarsa
   GTK3 uygulamaları açık temada kalır.
4. **Komut Çubuğu çok büyük** (~9.000 satır Swift: `V/Services/CommandBar/` 21 dosya + `V/UI/CommandBar/`), 18 kaynak
   türü, takma ad/sabitleme/gizleme, satır başına kısayol, betik çalıştırma, dosya arama. **Ağa hiç çıkmaz** (hesap
   makinesi, birim, tarih/saat dilimi tamamen yerel; `CommandBarDates.swift:6-10` döviz kurunu bilerek reddeder); dışarı
   çıkış yalnızca kullanıcının açtığı site/bağlantı ve eklediği betikler (`privacyNote`). **Yazılan sorgu saklanmaz**;
   yalnızca anahtarlı özetler (keyed digest) ve satır kullanım sayıları (`CommandBarSupport.swift:604-640, 705-736`).
   GNOME Overview araması uygulamalar, Ayarlar panelleri, dosyalar (Tracker), hesap makinesi + birim (gnome-calculator),
   emoji (Characters), dünya saati (Clocks) sağlayıcılarıyla bunun büyük kısmını zaten yapıyor (bölüm 11.7).
5. **Temizlik modu Wayland'de Shell modal kapmasıyla birebir yapılabilir**, hatta macOS'tan daha temiz: `Main.pushModal(actor,
   {actionMode: Shell.ActionMode.NONE})` tüm klavyeyi Shell'e alır, Shell/gsd kısayollarını (ses, parlaklık, Super,
   jestler) eylem modu filtresiyle susturur; fare çalışmaya devam eder. Erişilebilirlik izni gerekmez. Delikler: VT
   değiştirme (Ctrl+Alt+F*, mutter'ın maskelenemeyen bağlamaları) ve güç düğmesi (logind/gsd) (bölüm 11.4).
6. **Dairesel menünün fare yan tuşu ve dört parmak dokunma tetikleri Wayland'de eklentiden yapılamaz** (pencere üzerindeki
   işaretçi düğme olayları Clutter sahnesine uğramadan Wayland istemcisine gider; evdev yolu Aşama 4 ile düştü). Klavye
   kısayolu + basılı tut/bırak hareketi ve çark çizimi tam yapılabilir. Fly-Pie (GNOME 45+ dalı) bunun Shell eklentisi
   olarak yapılabildiğinin kanıtı.
7. **Island bağımlılıkları**: Vorssaint'te hızlı panel, karalama defteri ve komut çubuğu Island açıksa onun içinde açılır
   (`QuickLauncherService.swift:145-158`, `ScratchpadService.swift:89-110`, `notchCommandBar`). Ubikit'te bu dallar yok
   sayılır; yalnızca yüzer panel yolu taşınır.
8. **Karalama defteri düz metin + Markdown işaretleridir**, zengin metin değil: biçim çubuğu `**`, `*`, `~~`, `` ` ``,
   `# `, `- `, `1. `, `> `, `[..](url)` yazar (`ScratchpadSupport.swift:376-430`); önizleme isteğe bağlı ve depoyu
   değiştirmez. En çok 12 sekme, ad ≤40 karakter; metin uzunluğuna sınır yok. Tek JSON dosyası, 0600, 0,8 s debounce.

---

## 1. Ortak altyapı

- **Kısayollar**: her araç `QuickToolHotkey(id:)` (Carbon hotkey) taşır: hızlı panel 14, karalama defteri 18, komut
  çubuğu 20, dairesel menü 1700+profil sırası, komut çubuğu satır kısayolları 200+i (`grep QuickToolHotkey`). Kayıt
  başarısızsa ayarlarda turuncu "shortcut unavailable" (`QuickToolsSettings.swift:50-54`). Varsayılanlar
  (`V/Core/GlobalShortcut.swift:197-232`):

  | Araç | macOS varsayılanı | Varsayılan açık mı | Ubikit önerisi (çakışma yerelde kontrol edildi) |
  |---|---|---|---|
  | Hızlı panel | ⌃⌘V | evet (`Defaults.swift:1795`) | `<Control><Super>v` (boş) |
  | Dairesel menü | ⌃⌥⌘Space | özellik kapalı (`radialMenuEnabled=false`, :1513) | `<Control><Alt><Super>space` (boş) |
  | Karalama defteri | ⌃⌥⌘N | **hayır** (:1773) | `<Control><Alt><Super>n` (boş) |
  | Komut çubuğu | ⌥Space | **hayır** (:1775) | `<Alt>space` **GNOME pencere menüsüyle çakışır** (`activate-window-menu`); bkz. 12.3 |
  | Temizlik modu | – (kısayol yok) | – | – (panel/hızlı panel/komut çubuğu/dairesel menüden) |
  | Hızlı ayarlar, Duvar kağıdı | – | – | – |

- **Odak çalmayan yüzer paneller**: hepsi `.borderless + .nonactivatingPanel`, `level = .floating`, tüm Spaces'te
  (`canJoinAllSpaces, fullScreenAuxiliary`). Klavye için `canBecomeKey = true` alt sınıfı. Konum: imlecin olduğu ekranda
  yatay orta, dikeyde alttan %62 (hızlı panel, `QuickLauncherService.swift:369-383`) / %58 (karalama defteri,
  `ScratchpadService.swift:478-490`); ekran kenarından en az 16 pt.
- **Kapanma politikası**: dışarı tıklama (yerel + global fare monitörü) ve başka uygulamanın etkinleşmesi paneli gizler;
  Erişilebilirlik Klavyesi tıklamaları sayılmaz. Hızlı panelde bir araç panel içinde açıksa ya da düzenleme modundaysa
  dışarı tıklama kapatmaz (`dismissesOnOutsideInteraction`, `QuickLauncherService.swift:215-221`).
- **IME**: Esc ve Return, giriş yöntemi karakter oluştururken (marked text) her zaman IME'ye bırakılır (üç araçta da).
- **Ekran yakalayan araçlara 0,1-0,15 s ara**: panel kapandıktan sonra ekran görüntüsü/OCR/renk seçici/temizlik modu
  başlatılır ki panel görüntüye girmesin (`QuickLauncherService.swift:271-330`, `RadialMenuService.swift:766-791`).
- **Kullanılabilirlik**: bir araç hub'da kaldırılınca hızlı panelde/çarkta/komut çubuğunda satırı da kaybolur (ölü düğme
  bırakılmaz; `availableItems`, `RadialMenuService.swift:476-490`).

## 2. `quick_launcher` (Hızlı panel)

### 2.1 Kullanıcının gördüğü (`V/Services/QuickTools/QuickLauncherService.swift`, `V/UI/QuickLauncher/QuickLauncherView.swift`)

- Kısayolla açılan, 420 pt genişlikte, 22 pt köşeli HUD (`QuickLauncherView.swift:58-60`); 0,13 s solarak gelir.
  Üstte marka işareti, sol "kapat", sağ "ayar" (slider) düğmesi; altta kısayol ipucu + "Esc".
- **3 sütunlu ızgara** (`columns = 3`, :52) araç kutucukları: 46 pt ikon kutusu + ad. Etkin durumdaki araçta yeşil nokta
  (Uyanık tut açık, mikrofon kapalı, kayıt sürüyor). İlk 9 kutucukta 1-9 rozeti.
- Öğeler ve varsayılan sıra (`QuickLauncherItem`, :14-17): keepAwake, cleaner, toggles, micMute, screenOCR, colorPicker,
  clipboard, windowLayout, cleaning, homebrew, media, urlCleaner, uninstaller, screenshot, screenRecorder, cameraPreview,
  scratchpad. Her öğe hub'daki bir özelliğe bağlı; özellik kaldırılınca öğe ızgaradan, gizli listeden ve düzenleme
  modundan kaybolur. Sonradan eklenen öğe kayıtlı sıranın sonuna katılır.
- **Eylem** (`run`, :271-330): Uyanık tut / mikrofon yerinde aç-kapa (panel açık kalır); OCR, ekran görüntüsü, kayıt,
  renk seçici, kamera, karalama defteri, pano, temizlik modu → panel gizlenir, 0,1-0,15 s sonra araç açılır;
  pencere düzeni, Homebrew, medya, URL temizleyici, kaldırıcı, temizleyici, hızlı ayarlar → **araç panelin içinde açılır**
  (ızgaranın yerine geçer, "Geri" düğmesi; `hostedUtility`, View :91-110).
- **Düzenleme modu** (ayar düğmesi): kutucuklarda kırmızı "−" (gizle), sürükle-bırak ile yeniden sıralama, altta "ADD BACK"
  ("Geri ekle") gizli öğe kapsülleri. Dört araçta satır içi seçenek kartı (`hasQuickOptions`, :387-392): Uyanık tut
  (kapak kapalıyken uyanık + varsayılan süre 15/30/60/120/240/480 dk / süresiz), Mikrofon (menü çubuğu rozeti), Pano
  (geçmişi aç/kapa + sınır), Renk seçici (biçim HEX/RGB/HSL + çıplak HEX).
- Hepsi gizliyse boş durum metni ("All tools are hidden. Use the tune button to add them back.").

### 2.2 Klavye (`handlePanelKey`, :385-430)

| Tuş | Eylem |
|---|---|
| ←/→/↑/↓ | Izgara seçimini taşır (`QuickToolsSupport.gridIndex`) |
| Return / Enter | Seçili kutucuğu çalıştırır |
| 1…9 | n'inci görünür kutucuğu çalıştırır |
| Esc | Sırayla: içteki aracı kapat → seçenek kartını kapat → düzenleme modundan çık → paneli gizle |
| Kısayol tekrar | Aç/kapa (`toggle`, :145) |

⌘/⌃/⌥ basılıyken ızgara tuşları yok sayılır (alan içi metin düzenlemeye kalır).

### 2.3 Ayarlar ve kalıcılık

| Anahtar | Varsayılan | Anlam |
|---|---|---|
| `quickLauncherShortcutEnabled` | true | "Global shortcut" |
| `quickLauncherShortcut` | ⌃⌘V | Carbon id 14 |
| `quickLauncherItemOrder` | – | Sıra (`PanelLayout.itemOrder`, ham değer listesi) |
| `quickLauncherHiddenItems` | "" | Gizli öğe kimlikleri (serileştirilmiş küme) |
| `panelUtilityQuickLauncher` | true | Menü çubuğu panelinde "Hızlı paneli aç" kutucuğu |

Ayarlar sayfası (`QuickToolsSettings.swift:29-58`): "Open quick panel" düğmesi, açıklama, düzenleme ipucu, kısayol satırı.
İzin gerekmez; varsayılan kurulu.

## 3. `quick_toggles` (Hızlı ayarlar / "Hızlı eylemler")

### 3.1 Eylemler (`V/Services/QuickTools/QuickTogglesService.swift`, `V/UI/MenuPanel/QuickTogglesSection.swift`)

Sıra (`QuickToggleAction`, :11-12; varsayılan panel sırası): darkMode, keyboardLight, micMute, emptyTrash, ejectDisks,
hiddenFiles, desktopIcons, lockScreen, displayOff, screenSaver. Her biri ayrı görünürlük anahtarıyla gizlenebilir
(`panelToggle*`, `Defaults.swift:360-371`, hepsi varsayılan true; sıra `panelToggleOrder`). **Hiçbir şey gözlenmez veya
yoklanmaz**: durum (gizli dosyalar gösteriliyor mu vb.) satır çizilirken okunur.

| Eylem | macOS yolu | Geri bildirim | Onay |
|---|---|---|---|
| Karanlık moda geç / Açık moda geç | SkyLight özel `SLSSetAppearanceThemeLegacy` (dlopen, :70-78, :381-388) | Başlık mevcut moda göre değişir | yok |
| Klavye ışığı | Parlaklık servisinin anahtar + kaydırıcısı (yalnızca donanım varsa, `QuickTogglesSection.swift:141, 182-193`) | – | yok |
| Mikrofonu sustur | `micMute` özelliğine bağlı (ayrı hub özelliği) | – | yok |
| Çöp Sepeti'ni boşalt | AppleScript "tell Finder to empty trash" (:85-107) | çalışıyor / "Could not complete." | **evet**: "Empty the Trash?" / "All items in the Trash will be removed. This cannot be undone." |
| Tüm diskleri çıkar | `unmountAndEjectDevice` her harici birim (:130-152); süzgeç `shouldOfferEject` (`QuickTogglesSupport.swift:53-70`): yerel, kök değil, (harici veri yolu ya da çıkarılabilir/ejectable ortam); kullanıcı dışlama listesi (ad/UUID/bağlama yolu/son bileşen, büyük-küçük harf duyarsız) | "Ejecting…"/hata; aynı fiziksel diskin ikinci birimi zaten gittiyse hata sayılmaz | yok |
| Gizli dosyaları göster/gizle | Finder `AppleShowAllFiles` yaz + **Finder'ı yeniden başlat** (:113-117, :241-284) | "The Finder restarts to apply it." | yok |
| Masaüstü simgelerini gizle/göster | Finder `CreateDesktop` + yeniden başlatma | aynı | yok |
| Ekranı kilitle | özel `SACLockScreenImmediate`, yoksa ekran koruyucu (:159-166) | "Asks for the password to come back." | yok |
| Ekranı kapat | `pmset displaysleepnow` (:168-174) | – | yok |
| Ekran koruyucuyu başlat | ScreenSaverEngine.app (:176-181) | "Starts right away, on every display." | yok |

- Durum makinesi (:286-314): `running` iken ikinci tık yok sayılır; başarı durumu hemen temizler (satırın kendisi geri
  bildirim), hata 2,4 s görünür, izin eksikliği kalıcı ("needs permission" satırı izin gelene dek).
- İzin: yalnızca Çöp için Finder Otomasyonu (`FeatureCatalog.swift:360-362`); diğerleri izinsiz.
- Yüzeyler: menü paneli "Hızlı eylemler" sekmesi (`panelShowToggles`, true), hızlı panel içinde, dairesel menü
  (`RadialMenuQuickToggle`: dark/trash/eject/hidden/desktop/lock/displayOff/screenSaver, `RadialMenuSupport.swift:290-305`),
  komut çubuğu (`action.darkMode`, `action.emptyTrash` (satır içi onay), `action.ejectDisks`, `action.hiddenFiles`,
  `action.desktopIcons`, `action.lockScreen`, `action.displayOff`, `action.screenSaver`).
- Ayarlar sayfası (`QuickToolsSettings.swift:61-100`): karanlık mod düğmesi, klavye ışığı anahtar + %0-100 kaydırıcı,
  disk dışlama listesi, açıklama.

## 4. `cleaning_mode` (Temizlik modu)

### 4.1 Davranış (`V/Services/CleaningMode/CleaningModeManager.swift`, `CleaningUnlockCounter.swift`, `V/UI/CleaningMode/CleaningOverlayView.swift`)

- Başlatma: kısayolu **yok**. Menü çubuğu menüsü (`AppDelegate.swift:1555-1557`), menü paneli Araçlar kutucuğu
  (`panelUtilityCleaning`, true), hızlı panel, dairesel menü, komut çubuğu (`action.cleaningMode`), Ayarlar "Lock keyboard
  now" düğmesi.
- Kilit (:99-129): HID düzeyinde olay musluğu (`cghidEventTap`, `headInsertEventTap`) **klavye, değiştirici tuşlar,
  sistem tuşları (parlaklık/ses/medya/güç), kaydırma ve izleme dörtgeni jestlerini yutar**; **fare hareketi ve tıklamalar
  geçer** (:269-299). Erişilebilirlik izni yoksa kilitlemez, izin penceresi gösterir (asla çıkışsız kilit yok, :97-106,
  :428-440).
- Kilit süresince askıya alınanlar: klavye/fare tıklama debounce, orta tık, fare gezinme, fare düğme kısayolları,
  **dairesel menü** (:109-123); çıkışta her biri kendi tercihini yeniden okur (:197-206).
- **Kilit açma iki yol** (:17-19):
  1. **Esc'e 5 kez** üst üste (`unlockThreshold = 5`, :53). Kural (`CleaningUnlockCounter`, :29-43): otomatik tekrar
     sayılmaz; başka herhangi bir tuş (değiştiriciler dahil, flags-changed ile gelir) sayacı sıfırlar; iki Esc arası
     **≤6 s** (`pressWindow: 6.0`, :75-77; 2 s yavaş kullanıcıyı kilitliyordu, yorum :66-74). Sistem tuşları da
     (ses/parlaklık/güç) sayacı sıfırlar (`CleaningSystemKeyEvent`, :51-86).
  2. Kaplamadaki **"Unlock"** düğmesine fareyle tıklama.
- Fare tıklaması yarıdayken açma istenirse gerçek fare bırakması beklenir (sentetik bırakma üretilmez), en çok **5 s**
  (`CleaningMouseReleaseGate.releaseWaitLimit`, :16; `armReleaseDeadline`, Manager :143-153).
- Musluk zaman aşımıyla/kullanıcı girdisiyle kapatılırsa yeniden açılır (oturum etkinse); oturum değişirse (hızlı kullanıcı
  değiştirme) mod kapanır, askıya alınanlar oturum dönünce geri gelir (:79-93, :244-267). Ekran değişince kaplamalar
  yeniden kurulur (:403-413).
- **Kaplama** (her ekranda bir panel, `CGShieldingWindowLevel`, menü çubuğu ve tam ekranın üstünde; ilk tıklamayı kabul
  eder, :358-396):
  - Varsayılan: **tam siyah** ekran; ortada klavye simgesi, "Keyboard locked for cleaning", "Press Escape 5 times to
    unlock", 5 ilerleme noktası (12 pt), beyaz "Unlock" kapsülü, "Your mouse and trackpad still work".
  - `cleaningModeKeepScreenVisible` (false) açıksa: ekran görünür kalır, sağ üstte küçük HUD (başlık + alt yazı + 6 pt
    noktalar + "Unlock" düğmesi; View :68-114).
- Kalıcılık yok (mod geçici, yeniden başlatmadan sağ çıkmaz). Ayarlar (`QuickToolsSettings.swift:268-285`): "Lock keyboard
  now", açıklama, "Keep screen visible" + "Shows a discreet indicator in the corner of the screen instead of blacking out
  content."

## 5. `radial_menu` (Dairesel menü)

### 5.1 Kullanıcının gördüğü (`V/Services/RadialMenu/*`, `V/UI/RadialMenu/RadialMenuView.swift`, `V/UI/Settings/RadialMenuSettings.swift`)

- Kısayolla açılan çark: panel 400 pt, çark çapı 300, halka yarıçapı 112, eylem çipi 52, ortadaki göbek 76, ölü bölge
  yarıçapı 40, ilk vurgu için 8 pt hareket gerekir (`RadialMenuLayout`, `RadialMenuSupport.swift:959-970`). Dilim 0 saat
  12 yönünde, saat yönünde artar (`RadialMenuGeometry`, :975-1000).
- Konum: `radialMenuAtPointer` true → imleçte (ekrana sığdırılarak), false → ekran ortası ("At the pointer" / "At the
  screen center"; `beginSession`, `RadialMenuService.swift:415-421`). Küçükten büyüyerek gelir, kapanırken küçülerek solar
  (Reduce Motion dışında; `WheelMotion`, :928-978).
- Çarkta en çok **12 eylem** (`maxItemsPerWheel`, :638), **en fazla 2 seviye** (kök + bir alt menü, `maxDepth`, :640).
  Göbek alt menüde "geri" ipucu gösterir. Boş çark → bip, açılmaz (:357-360).
- **Açılma davranışı** (`radialMenuActivationMode`, varsayılan `pressOrHold`; `RadialMenuSupport.swift:424-454`):
  - `pressOrHold` ("Press or hold"): kısayolu basılı tut, bir dilime yönel, bırak → çalışır; ortada bırakırsan ya da kısa
    basarsan çark açık kalır (tıklayarak seçilir).
  - `press` ("Press to open"): bırakmanın etkisi yok; seçim, ikinci basış ya da dışarı tıklamaya kadar açık.
  - `hold` ("Hold to select"): çark yalnız basılıyken var; bırakınca vurgulu çalışır ya da kapanır.
  Basılı tutma yalnızca kısayolda değiştirici varsa ya da fare düğmesiyle açıldıysa geçerlidir (`startsHeld`).
- Klavye (`handleKeyDown`, :692-721): Esc = geri/kapat; Return = vurguluyu çalıştır; ←↑ / →↓ vurguyu döndürür (adaptif
  modda yapışkan moda geçer); 1-9 = n'inci dilim.
- **Profiller** (birden çok çark): her profilin adı (≤60 karakter), rengi (12 renk), kendi kısayolu, isteğe bağlı fare
  yan düğmesi ve "dört parmakla dokun" tetiği vardır (`RadialMenuProfile`, :70-101). Aynı kısayol iki profile verilemez;
  aynı fare düğmesi yalnızca ilk profilde geçerli (`sanitizedProfiles`, :912-938). Hazır şablonlar (`RadialMenuProfilePreset`,
  :147-224): Genel (oynat/duraklat, sonraki, ekran görüntüsü, `~/Downloads`, renk seçici, önceki), Ortam, Araçlar, Pencere
  düzeni (büyüt, sağ/alt/sol/üst yarı), Hızlı geçişler, Boş.
- **Eylem türleri** (`RadialMenuItem.Kind`, :232-262): uygulama aç, dosya/klasör aç (yoksa bip), bağlantı aç (şemasız
  girdi https'e normalleştirilir), **kısayola bas** (değiştiriciler bırakılınca sentetik tuş; 15 ms aralık, ≤1,5 s,
  :839-870), Vorssaint aracı (15 araç, :343-366), hızlı geçiş, pencere düzeni eylemi, ortam (oynat/duraklat, önceki,
  sonraki = sentetik medya tuşu; "Şimdi çalan" = kapak + başlık kartı), alt menü. Özel ad, SF simgesi (curated ~90 simge,
  :644-670) ya da özel ikon (PNG verisi JSON'da).
- **Şimdi çalan** (`RadialNowPlayingService.swift`): macOS MediaRemote özel çerçevesini **ayrı süreçte** bir köprüyle okur
  (başarısızlık = "Nothing playing"); kapak ≤12 MiB (`RadialMenuSupport.swift:519-532`). Yalnız çarkta bu öğe varsa
  oturum başında okunur.
- **Ağ**: tek ağ erişimi kullanıcı isteğiyle "Fetch Website Icon" — bağlantının host'unun `/favicon.ico`'su (kullanıcı
  adı/parola/sorgu atılarak), ≤2 MiB, ≤4096 px, PNG olarak yerelde saklanır; ayar metni "Connects to the website once to
  download its icon. Saved locally." (`RadialMenuSupport.swift:1015-1057`).

### 5.2 Ayarlar ve kalıcılık

| Anahtar | Varsayılan | Anlam |
|---|---|---|
| `radialMenuEnabled` | **false** | "Use the radial menu" (`Defaults.swift:1513`) |
| `radialMenuShortcut` | ⌃⌥⌘Space | İlk profilin geçiş tohumu |
| `radialMenuAtPointer` | true | Açılış yeri |
| `radialMenuMouseButton` | off | Eski tek-çark alanı (geçiş) |
| `radialMenuActivationMode` | `pressOrHold` | Açılma davranışı |
| `radialMenuItems` | – | Eski tek-çark öğeleri (JSON), profillere taşınır (`decodeProfiles`, :866-890) |
| `radialMenuProfiles` | – | `[RadialMenuProfile]` JSON: `id, name, color, shortcut, mouseButton, items[{id, kind, name, symbolName, payload, customIconData, children}], preset, trackpadTap` |
| `panelControlRadialMenu` | true | Menü panelinde kontrol |

Çözücü toleranslı: bozuk tek profil/öğe atlanır (`FailableRadialMenuProfile`). Ayar ekranı görsel bir çark tuvali
(`RadialMenuVisualCanvas.swift`: çipe tıkla düzenle, sürükle yer değiştir) + "Show as list", "Try it", "Reset", düğme
testi. İzin: kısayol/pencere düzeni/medya tuşu eylemleri ve yan düğme Erişilebilirlik ister (`needsAccessibility`, :778-800).

## 6. `scratchpad` (Karalama defteri)

### 6.1 Kullanıcının gördüğü (`V/Services/QuickTools/ScratchpadService.swift`, `ScratchpadSupport.swift`, `ScratchpadStore.swift`, `V/UI/Scratchpad/*`)

- Yüzer, **yeniden boyutlandırılabilir** panel: başlangıç 380×300, en küçük 280×220 (:441-476). Uygulama çalıştığı sürece
  kullanıcının verdiği yer/boyut korunur; ekran dışında kalırsa yeniden ortalanır (:125-129). Pencere arka planı
  sürüklenmez; başlık şeridi tutamaçtır.
- Üst: sekme şeridi (sekmeye tıkla seç; çift tık/sağ tık → "Rename scratchpad" / "Close scratchpad"), "+" ("New
  scratchpad"; 12'ye ulaşınca "You can keep up to %d scratchpads"), eylem menüsü; sağda iğne ("Keep open" /
  "Close when I click outside") ve kapat. Dolu bir sekmeyi kapatmak onay ister: "Delete “%@” and everything in it?"
  (`requiresCloseConfirmation`, Support :348-350).
- Gövde: düz metin düzenleyici (yer tutucu "Type anything. It saves by itself."), metin boyutu tercihi 10-22 pt
  (varsayılan 13).
- Alt çubuk (`ScratchpadView.swift:331-360`): Biçimlendirme (işaret çubuğunu aç; her açılışta kapalı başlar), Önizleme
  ("Show formatting"/"Edit text"; metin boşsa yok), Tümünü kopyala (✓ "Copied"), "Save as file" (`.txt`, önerilen ad
  "<sekme adı> yyyy-MM-dd.txt", :362-372), Temizle (tek ⌘Z ile geri alınır, :285-308).
- Biçim çubuğu işaretleri (`ScratchpadMark`, :376-430): Kalın `**`, İtalik `*`, Üstü çizili `~~`, Kod `` ` `` (seçimi
  sarar/çözer), Başlık (`# ` → `## ` → `### ` döngüsü), madde `- `, numaralı `1. `, alıntı `> `, Bağlantı
  (`[seçim](url)`, "url" yer tutucusu seçili). Her işaret tek geri almadır.
- **Markdown önizleme** isteğe bağlı, salt okunur; başlık 1-3, sırasız/sıralı liste (derinlikli), alıntı, kod bloğu,
  ayraç; depolanan metni asla değiştirmez (`markdownPreview`, :233-330).

### 6.2 Klavye (`ScratchpadFocusedShortcut`, Support :169-200; `installMonitors`, Service :556-610)

| Tuş | Eylem |
|---|---|
| ⌘T | Yeni sekme (sınırdaysa yutulur) |
| ⌘W | Seçili sekmeyi kapat (onaylı); tek sekme kaldıysa defteri gizle |
| ⌘F / ⌘G / ⇧⌘G | Bul / sonraki / önceki (sistemin bul çubuğu) |
| Esc | Bul çubuğu açıksa onu kapatır; sonra defteri gizler (IME kompozisyonu önceliklidir) |
| Kısayol tekrar | Aç/kapa |

Dışarı tıklama, iğne kapalıysa ve dışa aktarma penceresi açık değilse defteri gizler (`dismissesOnOutsideClick`, :226-228).

### 6.3 Depolama, saklama süresi, ayarlar

- Dosya: `~/Library/Application Support/<bundle>/Scratchpad.json` (0700/0600, `PrivateFileStore`), içerik
  `ScratchpadDocument {pads: [{id: UUID, name, text, modifiedAt?}], selectedID}` (Support :51-68). Eski
  `Scratchpad.txt` ve UserDefaults `scratchpadDocument` blob'u bir kez taşınır, sonra silinir (Store :18-57).
- **Kayıt**: her düzenlemeden **0,8 s sonra** (debounce, Service :191-196); gizlerken anında `flushSave`. Yazım atomik ve
  geri okunarak doğrulanır (Store :59-70); aynı belge tekrar yazılmaz. **Okunamayan belge hiçbir zaman kaydetmeye yetki
  vermez** (`canSave`; "Your notes could not be opened. They were left unchanged."). Yazım başarısızsa defterde kalıcı
  uyarı: "Your notes could not be saved. Copy them elsewhere before quitting."
- **Kendiliğinden temizle** (`scratchpadRetention`, varsayılan `never`; `day` 86.400 s, `week` 7 g, `month` 30 g;
  Support :9-31): **açılışta** her sekmeye ayrı uygulanır; son düzenlemesi süreden eski sekmenin metni boşaltılır (sekme
  kalır). Saat geriye giderse temizlemez.
- Ad kuralları: boşluklar tek boşluğa, ≤40 karakter; varsayılan "<Karalama defteri> 1, 2, …" (:331-346).

| Anahtar | Varsayılan | Anlam |
|---|---|---|
| `scratchpadShortcutEnabled` / `scratchpadShortcut` | **false** / ⌃⌥⌘N | Kısayol (`Defaults.swift:1773-1774`) |
| `scratchpadRetention` | `never` | "Clear on its own" |
| `scratchpadCloseOnClickOutside` | true | "Close when I click outside" (iğnenin başlangıç durumu) |
| `scratchpadBackgroundOpacity` | 0.0 | 0…1, adım 0,05: "Translucent" ↔ "Opaque" (materyal üstü dolgu) |
| `scratchpadTextSize` | 13 | 10…22 |
| `panelUtilityScratchpad` | true | Menü paneli kutucuğu |

Ayarlar dışa aktarma/yedeklemesine defter de dahil (`prepareForSettingsBackup`, :256-272). İzin yok.

## 7. `command_bar` (Komut çubuğu)

### 7.1 Kullanıcının gördüğü (`V/Services/CommandBar/CommandBarService.swift` ve 20 yardımcı dosya; `V/UI/CommandBar/CommandBarView.swift`)

- Kısayolla açılan, **odak çalmayan** tek alanlı panel (~560×380, `CommandBarService.swift:3295-3345`); önceki uygulama
  odakta kalır, bu yüzden "yazdır/yapıştır" eylemleri imlecin olduğu yere düşer. Alan solundaki işaretten **sürüklenip
  her yere konabilir**, çift tıkla ortalanır (`commandBarPositionOffset` "dx,dy").
- Boş alan: öneriler + kategoriler ("Suggestions", "Everything it can do", "All" + kaynak kategorileri; ←/→ ile gezilir).
  `commandBarCompactMode` (false) açıksa boş alan hiçbir şey göstermez.
- Yer tutucu "Type what you want to do"; sonuç yoksa "Nothing here by that name." + "See suggestions".
- **Modlar** (`Mode`, :17-45): arama; **argüman** (ör. "Volume", "Display brightness": sayı ister, "%d to %d",
  "Return applies · Esc goes back"); **onay** (yıkıcı eylemler: Çöp, yeniden başlat, kapat, oturumu kapat, uygulamadan
  çık/zorla çık; "Return confirms · Esc cancels"); kaldırma incelemesi; **satır eylemleri** (⌘K: "Pin to the top",
  "Give it your own name", "Never show this", "Forget how often I use this", "Give it a shortcut", "Show in Finder");
  takma ad girişi; kısayol yakalama.

### 7.2 Kaynaklar (`CommandBarSource`, `CommandBarPreferences.swift:8-36`; her biri Ayarlar'da kapatılabilir, `actions` hariç)

| Kaynak | İçerik | macOS mekanizması |
|---|---|---|
| `actions` | Vorssaint eylemleri (~40 satır: ekran görüntüsü, OCR, pano penceresi, renk seçici, Uyanık tut "Keep awake for %@", mikrofon, ses aç/kapa, ses/parlaklık argümanlı, Wi-Fi aç/kapa, hızlı geçişler, raf, karalama defteri, hızlı panel, temizlik modu, URL temizle, ayarlar…) + her açık/kapalı tercih için otomatik "Turn on/off %@" satırı (`toggleEntries`, Catalog :199+) | dahili |
| `apps` | Kurulu uygulamalar (aç) | dosya sistemi taraması |
| `menus` | **Öndeki uygulamanın menü komutları** (+ kendi kısayolunu öğretir), derinlik ≤4, ≤400 öğe (`CommandBarMenus.swift:19-30`) | Erişilebilirlik |
| `windows` | Açık pencereler | Erişilebilirlik |
| `quitApps` | "Quit %@", "Restart %@", "Force Quit %@…" (onaylı) | NSRunningApplication |
| `uninstallApps` | "Uninstall %@…" (kaldırıcıya gider) | – |
| `settingsPages` / `macSettings` | Vorssaint ayar sayfaları / macOS Ayarlar bölmeleri (açılışta bir kez taranır) | – |
| `snippets` | Metin parçaları (imlece yazar) | `textSnippets` özelliği |
| `clipboard` | Pano geçmişi ("Paste from history") | `clipboardHistory` |
| `emoji` | Unicode adlarıyla tüm emoji, popülerler önce; `:` öneki yalnız emoji arar; ten rengi tercihi (`CommandBarEmoji.swift`) | yerel |
| `folders` | İndirilenler, Belgeler, Masaüstü, Filmler, Resimler, Müzik (`CommandBarExtras.swift` standardFolders) | – |
| `answers` | Pil, Bellek, Depolama, Bugün, Saat (kopyalanabilir; "Return copies") | yerel |
| `calculator` | **Katı** hesap makinesi (yalnız tamamen matematiksel girdi; yüzde, eksik kapanış parantezi, radyan; `CommandBarMath.swift`), **birim dönüştürme** ("100 km to mi", "20c to f", "5 gb to mb"; aynı ailede, "to/in/…" çok dilli), **tarih/saat** ("3 hafta sonra", "X tarihine kaç gün", "saat Tokyo'da"; saat dilimi veritabanı, **ağ yok**), **renk** ("#a2b3b4 to rgb") | yerel |
| `selection` | **Seçili metin** (≤20.000 karakter): kopyala, aramada kullan, BÜYÜK/küçük/Başlık Düzeni, rafa koy, say ("Words: %d, characters: %d"), bağlantıyı temizle (`CommandBarSelection.swift`) | Erişilebilirlik |
| `links` | Kullanıcının kaydettikleri: site/bağlantı (yer tutucular: yazılan sorgu, pano, seçim, bugün), klasör/dosya, **betik** (yerel çalıştırılabilir; ad + argüman; yazma durunca 0,25 s debounce ile çalışır, çıktı ≤64 KiB satırda gösterilir; "argümansız da çalış" ve "kendi kısayoluyla çubuğu açmadan çalış" seçenekleri) (`CommandBarLinks.swift:13-60`, `CommandBarScriptRunner.swift:20, 90`) | – |
| `files` | Kullanıcının adlandırdığı klasörlerde **dosya adı** araması; **varsayılan hiç klasör yok = dosya araması kapalı**; sorgu ≥2 karakter, ≤1000 aday, ≤200 sonuç; gizli yollar ve paket içleri asla; yok sayılacak adlar listesi (`*.log` biçimi) (`CommandBarFileSearchSupport.swift:15-34`, `Defaults.swift:609-614`) | Spotlight `MDQuery` |
| `killProcess` | Süreç sonlandırma | Aşama 8 özelliği |

Güç eylemleri (`CommandBarExtras.swift:47-90`): Uyku (onaysız), Yeniden başlat / Kapat / Oturumu kapat (çubukta onay +
sistemin kendi onayı).

### 7.3 Arama ve sıralama

- Normalleştirme: büyük-küçük harf, aksan ve genişlik duyarsız, **yerel ayarsız** katlama (Türkçe I/ı tuzağı bilerek
  önleniyor; `CommandBarSearch.normalized`, `CommandBarSupport.swift:176-190`), görünmez karakterler atılır.
- Sıralama sinyalleri: eşleşme kalitesi + kullanım sıklığı/yakınlığı (`commandBarUsage`: satır başına sayı ≤999 ve son
  kullanım, en çok 200 satır, `CommandBarUsage`, :604-640) + **sorgu alışkanlığı** (hangi önekten sonra hangi satır
  seçildi; yazılan metin değil, yerel anahtarla özetlenmiş önek saklanır, ≤320 özet, sorgu başına ≤4 satır;
  `commandBarQueryHabits` + `commandBarQueryHabitKey`) + oturumluk bellek (`CommandBarQueryMemory.swift`: 60 sorgu, önek
  ≤12, artış ≤3) + sabitlemeler.
- Satır başına küresel kısayol (≤64, `CommandBarRowShortcuts.swift:16`): çubuk açılmadan satırı çalıştırır; uygulama
  satırında kısayol, uygulama öndeyse gizler (aç/kapa).

### 7.4 Klavye (`installMonitors`, `CommandBarService.swift:3398-3560`)

| Tuş | Eylem |
|---|---|
| Return | Seçiliyi çalıştır / argümanı uygula / onayla |
| ⌘Return | Bulunduğu yerde göster (Finder) |
| ↑/↓, ⌃P/⌃N | Seçim (eylem listesinde de) |
| ←/→ | Alan boşken kategori değiştir |
| Tab | Seçili satırın adını tamamla |
| ⌘1…⌘9 | n'inci satırı çalıştır |
| ⌘K | Satır eylemleri |
| ⌘P | Sabitle/çöz |
| ⌘, | Ayarlar → Komut çubuğu |
| ⌘Q/W/M/H | **Yutulur** (Vorssaint'in menüsü yanlışlıkla kapanmasın) |
| Esc | Bir adım geri (argüman/onay/eylem → arama → kapat) |
| Onay varken yazmak | Onayı iptal eder (yıkıcı Return silahlı kalmasın) |

IME kompozisyonu sırasında Return/oklar IME'ye aittir.

### 7.5 Ayarlar ve kalıcılık (`V/UI/Settings/CommandBarSettings.swift`, `CommandBarAppShortcutsView.swift`)

| Anahtar | Varsayılan | Anlam |
|---|---|---|
| `commandBarShortcutEnabled` / `commandBarShortcut` | **false** / ⌥Space | "Global shortcut to open the bar" |
| `commandBarCompactMode` | false | Boş alan önerisiz |
| `commandBarASCIILayoutEnabled` | false | Açıkken ABC düzenine geç, kapanınca geri al |
| `commandBarDisabledSources` | "" | Kapatılan kaynaklar |
| `commandBarAliases` / `commandBarPins` / `commandBarHidden` | "" | Takma adlar {satır: ad} / sabitler (sıralı) / hiç gösterme |
| `commandBarLinks` | – | `[CommandBarLink]` JSON (`id, name, kind(link|place|script), destination, runsWithoutArgument, runsDirectly`) |
| `commandBarRowShortcuts` | – | {satır: kısayol} |
| `commandBarFileScopes` / `commandBarFileIgnores` | "" | Satır başına bir klasör (`~` ile) / yok sayılan adlar |
| `commandBarEmojiSkinTone` | "" | Sarı varsayılan |
| `commandBarUsage`, `commandBarQueryHabits`, `commandBarQueryHabitKey` | – | Öğrenme verisi ("Forget what I use most" ile silinir) |
| `commandBarPositionOffset` | "" | Sürüklenen konum |
| `panelUtilityCommandBar` | true | Menü paneli kutucuğu |
| `uninstallerCommandBarEnabled` / `killProcessCommandBarEnabled` | false / true | İlgili kaynaklar |

Ayar sayfası: kaynak listesi ("What the bar searches"), "Names you gave", "Pinned", "Never shown", "Your shortcuts"
(bağlantı/klasör/betik ekleme), "Rows with their own shortcut", "App shortcuts" (uygulama başına takma ad + kısayol),
"Search your files" (klasörler + yok sayılanlar), kompakt mod, ten rengi, ABC düzeni, gizlilik notu.
**Gizlilik**: "Search runs on this Mac with no account or cloud, and what you type leaves it only through sites you open
or scripts you add." Ayarlar altyazısı: "Nothing you type is saved." Erişilebilirlik izni (menüler, pencereler, seçim,
imlece yazma).

## 8. `wallpaper` (Duvar kağıdı)

### 8.1 Davranış (`V/Services/Wallpaper/*`, `V/UI/MenuPanel/WallpaperSection.swift`)

- **Yalnızca menü panelindeki "Duvar kağıdı" sekmesi** (`panelShowWallpaper`, true): filtre seçici **Tümü / Sizin
  resimleriniz / Apple** (`wallpaperFilter`, varsayılan `all`), **3 sütunlu** küçük resim ızgarası, **sayfa başına 24**
  (`pageSize`, `WallpaperSupport.swift:229`), "Önceki/Sonraki"; küçük resme tıkla → uygula. Üstte "Add image", "Add
  folder", kaldırma modu ("Remove"/"Done"), ulaşılamayan kaynak çipi "Unavailable".
- Kaynaklar: (a) Apple sabit duvar kağıtları `/System/Library/Desktop Pictures` (dinamik/video olanlar değil, ilk taramadan
  sonra önbellekte); (b) kullanıcının eklediği görseller/klasörler (güvenlik kapsamlı yer imleri, `wallpaperOwnBookmarks`);
  klasör taraması **özyinelemeli**, gizli dosyalar, sembolik bağlar ve paketler atlanır (`images(inFolder:)`, :166-193),
  uzantılar `heic, jpg, jpeg, png, tif, tiff, gif, bmp, webp` (:75-77). Klasör içinden tek resim kaldırmak dosyayı
  silmez, dışlama listesine yazar (`wallpaperExcludedOwnPaths`). Ad sırası yerel duyarlı, büyük-küçük harf duyarsız.
- Uygulama (`apply`, `WallpaperService.swift:219-280`): iCloud yer tutucusu ise önce indirilir ("Downloading…"); "doldur"
  kırpması ile `NSWorkspace.setDesktopImageURL` hedef ekranlara; `wallpaperApplyAllDisplays` (true; etiket "Show on all
  Spaces") açıksa tüm ekranlar **ve** WallpaperAgent deposu plist'i yamanıp ajan yeniden başlatılır (tüm Spaces); kapalıysa
  yalnız imlecin ekranı (`targetScreenIDs`, Support :252-260). Daha yeni bir uygulama eskisini iptal eder (jeton).
  Hatalar: "Could not download the wallpaper" / "Could not set the wallpaper".
- **Döndürme, zamanlayıcı, karışık sıra, açık/koyu çifti yok.** Ayarlarda yalnızca "Show on all Spaces" ve "Open Wallpaper
  settings" (`QuickToolsSettings.swift:175-192`). Varsayılan kurulu değil; izin yok.

## 9. Katalog meta verisi (Vorssaint)

| Vorssaint id | Başlık (enUS) | Hub açıklaması | Kurulu gelir | İzinler | enabledKeys | SF simgesi |
|---|---|---|---|---|---|---|
| `quickLauncher` | "Quick panel" | "A floating panel with your favorite tools, summoned by a shortcut from anywhere." | evet | – | – | `wand.and.rays` |
| `quickToggles` | "Quick toggles" | "One-click actions like dark mode and Trash" | evet | automationFinder | – | `togglepower` |
| `cleaningMode` | "Cleaning Mode" | "Locks the keyboard so you can clean safely." | evet | accessibility | – | `bubbles.and.sparkles` |
| `radialMenu` | "Radial menu" | "Opens a wheel of your favorite actions around the pointer" | evet | accessibility | `radialMenuEnabled` | `circle.grid.cross` |
| `scratchpad` | "Scratchpad" | "Floating pads for short-lived notes" | evet | – | – | `note.text` |
| `commandBar` | "Command Bar" | "One field that finds and runs everything the app does" | evet | accessibility | – | `command` |
| `wallpaper` | "Wallpaper" | "Pick a still wallpaper without opening System Settings" | **hayır** | – | – | `photo.on.rectangle` |

Kaynak: `V/Core/FeatureCatalog.swift:29-31, 172-201, 270-290, 350-365, 469-484`; açıklamalar ilgili `*Strings.swift`.

## 10. Yeniden kullanılabilir dizeler (enUS → Vorssaint'in mevcut Türkçesi)

- Hızlı panel (`V/Core/Localization.swift:2605-2611` → `V/Core/Localizations/Strings+Turkish.swift:211-217`): "Quick panel" →
  "Hızlı panel"; "A floating panel with your favorite tools, summoned by a shortcut from anywhere." → "En sevdiğiniz
  araçları toplayan, her yerden kısayolla açılan yüzen bir panel."; "Open quick panel" → "Hızlı paneli aç"; "Use the tune
  button to choose, hide and drag the tools around." → "Araçları seçmek, gizlemek ve sürüklemek için ayar düğmesini
  kullanın."; "All tools are hidden…" → "Tüm araçlar gizli. Geri eklemek için ayar düğmesini kullanın."; "Add back" →
  "Geri ekle"; "Arrows navigate, Enter opens, 1 to 9 open directly" → "Oklar gezinir, Enter açar, 1-9 doğrudan açar".
- Hızlı ayarlar (`V/Core/QuickToggleStrings.swift:60-86` → `:116-142`): "Quick toggles" → **"Hızlı eylemler"**; "Switch to
  dark mode/light mode" → "Karanlık moda geç"/"Açık moda geç"; "Empty the Trash" → "Çöp Sepeti’ni boşalt"; "Empty the
  Trash?" → "Çöp Sepeti boşaltılsın mı?"; "All items in the Trash will be removed. This cannot be undone." → "Çöp
  Sepeti’ndeki tüm öğeler kaldırılacak. Bu geri alınamaz."; "Eject all disks" → "Tüm diskleri çıkar"; "Show/Hide hidden
  files" → "Gizli dosyaları göster/gizle"; "Hide/Show desktop icons" → "Masaüstü simgelerini gizle/göster"; "Lock the
  screen" → "Ekranı kilitle"; "Turn off the display" → "Ekranı kapat"; "Could not complete." → "Tamamlanamadı.". Ubikit'te
  "Çöp Sepeti" yerine GNOME'un terimi **"Çöp"**, "Finder yeniden başlar" ve "Mac" geçenler atılmalı/"bilgisayar" olmalı.
- Temizlik modu (`Localization.swift:3249, 3271-3280` → `Strings+Turkish.swift:854, 876-885`): "Cleaning Mode" → "Temizleme
  Modu"; "Keyboard locked for cleaning" → "Klavye temizlik için kilitlendi"; "Press Escape 5 times to unlock" → "Kilidi
  açmak için Esc tuşuna 5 kez bas"; "Unlock" → "Kilidi aç"; "Your mouse and trackpad still work" → "Fare ve izleme dörtgeni
  çalışmaya devam eder"; "Keep screen visible" → "Ekranı görünür tut"; "Lock keyboard now" → "Klavyeyi şimdi kilitle".
  (Erişilebilirlik dizeleri Ubikit'te gereksiz.) Katalog adı "Cleaning Mode" Ubikit'te "Temizlik modu" mu "Temizleme
  modu" mu — tek terim seçilmeli.
- Dairesel menü (`V/Core/RadialMenuStrings.swift:134-236` → `:344-449`): "Radial menu" → "Dairesel menü"; "Opens a wheel of
  your favorite actions around the pointer" → "İşaretçinin çevresinde en sevdiğiniz eylemlerden oluşan bir çark açar";
  "Hold the shortcut, point at an action and release. A quick press keeps the wheel open." → "Kısayolu basılı tutun, bir
  eyleme yönelin ve bırakın. Kısa bir basış çarkı açık tutar."; "At the pointer"/"At the screen center" →
  "İşaretçide"/"Ekranın ortasında"; "A wheel holds up to 12 actions." → "Bir çark en fazla 12 eylem alır."; açılma
  davranışları → "Bas veya basılı tut"/"Açmak için bas"/"Seçmek için basılı tut"; şablonlar → "Genel/Ortam/Araçlar/Pencere
  düzeni/Hızlı geçişler/Boş". "Vorssaint tool" → "Ubikit aracı" olmalı.
- Karalama defteri (`V/Core/ScratchpadStrings.swift:77-121` → `:171-215`): "Scratchpad" → "Karalama defteri"; "Type anything.
  It saves by itself." → "Bir şeyler yazın. Kendiliğinden kaydedilir."; "Copy all" → "Tümünü kopyala"; "Save as file" →
  "Dosya olarak kaydet"; "Clear on its own" → "Kendiliğinden temizle"; "Never/After a day/week/month unused" → "Hiçbir
  zaman/Bir gün/hafta/ay kullanılmayınca"; "Close when I click outside" → "Dışarı tıklayınca kapat"; "Keep open" → "Açık
  tut"; "Delete “%@” and everything in it?" → "“%@” ve içindeki her şey silinsin mi?"; işaret adları (Kalın, İtalik,
  Üstü çizili, Başlık, …) hepsi mevcut.
- Komut çubuğu (`V/Core/CommandBarStrings.swift:201-368` → `:537-705`): "Command Bar" → "Komut çubuğu"; "Type what you want to
  do" → "Ne yapmak istediğinizi yazın"; "Nothing here by that name." → "Bu adda bir şey yok."; "What the bar searches" →
  "Çubuğun aradıkları"; "Your shortcuts" → "Kısayollarınız"; gizlilik notu TR'de var ("Mac" → "bilgisayar").
- Duvar kağıdı (`V/Core/WallpaperStrings.swift:57-81` → `:109-133`): "Wallpaper" → "Duvar kağıdı"; "All/Your pictures/Apple" →
  "Tümü/Sadece sizinki/Sadece Apple" ("Apple" → "Sistem" olmalı); "Add image/folder" → "Görüntü/Klasör ekle"; "Could not
  set the wallpaper" → "Duvar kağıdı ayarlanamadı"; "Previous/Next" → "Önceki/Sonraki".

---

## 11. Linux / GNOME 46 Wayland fizibilitesi

### 11.1 Ortak Shell API'leri (yerelde GNOME Shell 46.0, mutter-14 typelib'leri ve `libshell-14.so` JS kaynakları incelendi)

- **Kısayollar**: mevcut `ShortcutManager` (`extension/ubikit@furkan.github.io/shortcuts.js`) + `Main.wm.addKeybinding(key,
  settings, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT, Shell.ActionMode.NORMAL|OVERVIEW, cb)`. Şemadaki
  `ubikit-*-shortcut` (`as`) deseni yeni araçlar için aynen sürer. **Dinamik sayıda kısayol** (çark profilleri, komut
  çubuğu satır kısayolları) GSettings anahtarı gerektiren `addKeybinding`'e uymaz; çözüm
  `global.display.grab_accelerator(accel, Meta.KeyBindingFlags.NONE)` + `accelerator-activated` sinyali (gsd medya
  tuşlarının da kullandığı yol) — bu durumda eylem modu filtresini kendimiz yapmalıyız (`Main.actionMode`).
  GNOME kısayolunu devralma için Ubikit'te zaten `crates/ubikitd/src/desktop/keybindings.rs` var (Super+V için
  `toggle-message-tray`); Alt+Space (`activate-window-menu`) gerekiyorsa aynı mekanizma.
- **Modal Shell yüzeyleri**: `Main.pushModal(actor, {actionMode})` = `global.stage.grab(actor)` + klavye odağı +
  `Main.actionMode` değişimi (`/org/gnome/shell/ui/main.js:732-775`). `grab.get_seat_state() & Clutter.GrabState.KEYBOARD`
  ile kapmanın tuttuğu kontrol edilmeli (başka bir istemci popup kapması tutuyorsa başarısız olabilir). Pano hızlı penceresi
  (Aşama 5) bu deseni zaten kullanıyor; hızlı panel, çark ve komut çubuğu aynı iskelete oturur. Dışarı tıklama:
  modal aktörün `button-press-event`'inde koordinat kutu dışındaysa kapat.
- **Odak çalmama**: Shell aktörü bir Wayland penceresi değildir; modal kapma odaktaki pencereyi değiştirmez
  (`popModal` sonrası klavye odağı önceki pencereye döner). Bu, macOS'taki "nonactivatingPanel"ın birebir karşılığı ve
  "imlecin olduğu yere yaz/yapıştır" eylemleri için gerekli olan şey. Yazma: Aşama 5'in sanal klavye/yapıştırma yardımcısı
  (`clipboard/paster.js`).
- **İmleç/ekran**: `global.get_pointer()`, `Main.layoutManager.monitors`, `global.display.get_current_monitor()`;
  `Main.layoutManager.addTopChrome`/`uiGroup`. HiDPI: `St.ThemeContext.get_for_stage(global.stage).scale_factor`.
- **GTK4 yardımcı pencereler** (Raf deseni, Aşama 5): uzun metin düzenleme gereken yerde (karalama defteri) Shell aktörü
  yerine ayrı GTK4 süreç + Shell'in `MetaWindow`'u konumlandırması (`move_resize_frame`, `make_above`, `stick`) daha
  sağlıklı. GNOME 46'da layer-shell yok.
- **Hızlı Ayarlar API'si**: `QuickToggle`, `QuickMenuToggle`, `QuickSlider`, `SystemIndicator` dışa açık;
  `Main.panel.statusArea.quickSettings.addExternalIndicator(indicator, colSpan)` (`/org/gnome/shell/ui/panel.js:622-629`).
  GNOME 46'da yerleşik öğeler (panel.js:524-604): Ağ/Wi-Fi, Bluetooth, Güç modu, **Gece ışığı**, **Koyu stil**,
  **Klavye arka ışığı** (`status/backlight.js`, gsd Power D-Bus), Uçak modu (rfkill), Otomatik döndürme, ses
  çıkış/giriş ve parlaklık kaydırıcıları, kamera/konum/uzak erişim göstergeleri, alt satırda Ekran görüntüsü, Ayarlar,
  **Kilitle**, Güç menüsü. **Rahatsız etmeyin** Hızlı Ayarlar'da değil, bildirim/takvim menüsündeki anahtardır
  (`org.gnome.desktop.notifications show-banners`).

### 11.2 `quick_launcher` → **full**, taraf **shell**

- Shell modal: St `BoxLayout` + 3 sütunlu ızgara (`St.Widget` + `Clutter.GridLayout`), `St.Button` kutucuklar, `St.Icon`
  sembolik ikonlar; 1-9, oklar, Return, Esc birebir. Düzenleme modu (gizle/geri ekle) kolay; **sürükle-bırak sıralama**
  Shell `imports.ui.dnd` (`DND.makeDraggable`) ile yapılabilir ama en çok kod isteyen kısım — ilk sürümde "sola/sağa
  taşı" düğmeleri yeterli olabilir.
- Öğeler Ubikit'te bugün var olanlarla sınırlı: `keep_awake`, `mic_mute`, `clipboard_history` (hızlı pencere),
  `url_cleaner`, `shelf`, `paste_plain`?, + Aşama 6'nın `quick_toggles`, `cleaning_mode`, `scratchpad`, `command_bar`,
  `radial_menu`; Aşama 7/8 araçları (ekran görüntüsü, renk seçici, OCR, kayıt, kamera, temizleyici…) geldikçe katılır
  (Vorssaint'teki "özellik kurulu değilse görünmez" kuralı tam bunu sağlar).
- **"Araç panelin içinde açılır"** (Homebrew, medya, kaldırıcı…) Ubikit'te karşılıksız: o araçlar Aşama 7/8'de GTK
  ayarlar uygulamasında yaşıyor. Öneri: hızlı panel ya üst bar panelindeki ilgili kartı açar ya da ayarlar sayfasını açar;
  `quick_toggles` ve `url_cleaner` kartları Shell'de zaten var olduğundan panel içinde barındırılabilir.
- Satır içi seçenek kartları (Uyanık tut süresi, pano sınırı, mikrofon rozeti) daemon `Invoke`/ayar çağrılarıyla kolay.
- GNOME karşılığı yok (Overview uygulama ızgarası uygulamalar içindir). Üst bar Ubikit paneli "Araçlar" sekmesi aslında
  aynı içeriği taşıyor: hızlı panel = "Araçlar sekmesinin ekran ortasında, kısayolla açılan hâli".
- Risk: düşük. Kısayol `<Control><Super>v` (Ubikit Super+V'yi pano için kullanıyor; `<Super><Control>1..9` GNOME'da dolu,
  V boş, yerelde doğrulandı).

### 11.3 `quick_toggles` → **partial** (GNOME'da olanlar tekrarlanmaz), taraf **both**

| Vorssaint eylemi | GNOME 46 / Ubuntu'da durum | Ubikit yolu | Not |
|---|---|---|---|
| Karanlık/açık mod | **Var** (Koyu Stil hızlı ayarı) | Gerekirse `org.gnome.desktop.interface color-scheme` + **Ubuntu Yaru yaması**: `gtk-theme`/`icon-theme` `Yaru`↔`Yaru-dark` (+gedit şeması) — darkMode.js'teki mantık kopyalanmalı ya da Shell'in kendi `QuickSettings` öğesinin `clicked`'i tetiklenmeli | Ayrı satır yalnız komut çubuğu/çark/hızlı panel için değerli |
| Klavye ışığı | **Var** (Klavye arka ışığı hızlı ayarı, donanım varsa) | gsd `org.gnome.SettingsDaemon.Power.Keyboard` | Tekrar etme |
| Mikrofonu sustur | Ubikit Aşama 1 `mic_mute` | mevcut | – |
| Çöpü boşalt | Yok (Nautilus'ta Çöp görünümünden) | daemon: `gio` (`Gio.File('trash:///')` içeriklerini sil) ya da `gio trash --empty` eşdeğeri; tüm bağlı birimlerin `.Trash-$UID`'i dahil. **Onay şart** | Kalıcı silme; Ubikit ilkesi gereği onay penceresi |
| Tüm diskleri çıkar | Yok (Dosyalar/ding'de tek tek) | Shell `Gio.VolumeMonitor.get().get_mounts()` → `can_eject()` ? `eject_with_operation` : `unmount_with_operation` (Shell'in `Gio.MountOperation`'ı parola/meşgul diyaloglarını gösterir) ya da daemon UDisks2 (`Filesystem.Unmount` + `Drive.Eject`/`PowerOff`). Süzgeç: `/` ve iç sabit diskler hariç, ağ paylaşımları hariç, kullanıcı dışlama listesi | Ubikit `connected_devices` (Aşama 2) zaten disk listesi tutuyor; birleşmeli |
| Gizli dosyalar | Nautilus'ta Ctrl+H | gsettings `org.gtk.gtk4.Settings.FileChooser show-hidden` (Nautilus 46 **canlı** dinler, yeniden başlatma yok; yerelde `strings nautilus` ile doğrulandı) + istenirse GTK3 dosya seçici için `org.gtk.Settings.FileChooser show-hidden`. `org.gnome.nautilus.preferences show-hidden-files` **eskimiş ve yok sayılıyor** (gsettings describe) | Vorssaint'teki "Finder yeniden başlar" adımı tamamen düşer |
| Masaüstü simgeleri | Ubuntu'da masaüstü = `ding@rastersoft.com` eklentisi | (a) eklentiyi kapat/aç (`Main.extensionManager.disableExtension`/`enableExtension` ya da `org.gnome.shell enabled-extensions`); (b) ding ayarları (`show-home`, `show-trash`, `show-volumes`) yalnız özel simgeleri gizler, `~/Desktop` dosyalarını gizlemez. `org.gnome.desktop.background show-desktop-icons` eski Nautilus anahtarı, ding okumaz | (a) kullanıcının eklenti listesini değiştirir → kalıcı ayar; açık onay/geri alma metni gerekir |
| Ekranı kilitle | **Var** (Hızlı Ayarlar Kilitle, Super+L) | Shell `Main.screenShield.lock(true)` | Yalnız çark/komut çubuğu için |
| Ekranı kapat | Yok (yalnız boşta karartma) | `org.gnome.Mutter.DisplayConfig` `PowerSaveMode` = 3 (yazılabilir D-Bus özelliği; gsd de bunu kullanır) ya da `org.gnome.ScreenSaver.SetActive(true)` (kilit açıksa kilitler de) | İlk girdide ekran geri gelir; doğrulanmalı |
| Ekran koruyucu | GNOME'da ekran koruyucu yok, yalnız karartma/kilit | "Ekranı kapat" ile birleştir ya da düşür | – |
| (Linux'a özgü ek) Gece ışığı, Rahatsız etmeyin, Wi-Fi, Bluetooth | Gece ışığı/Wi-Fi/Bluetooth Hızlı Ayarlar'da; RE bildirim menüsünde | `org.gnome.settings-daemon.plugins.color night-light-enabled`; `org.gnome.desktop.notifications show-banners`; NetworkManager `WirelessEnabled` (D-Bus özelliği, polkit `enable-disable-wifi` yerel oturumda izinli); BlueZ/gsd `org.gnome.SettingsDaemon.Rfkill BluetoothAirplaneMode` | Yalnız komut çubuğu/çark satırı olarak anlamlı; panel satırı tekrar olur |

- Taraf: dark mode, kilit, eject (GVolumeMonitor), ding = Shell; çöp, gizli dosyalar, NM/rfkill = daemon (ya da hepsi
  Shell'de `Gio.Settings`/`Gio.DBus` — Ubikit mimari kuralı "eklenti ayar yazmaz" olduğu için **gsettings yazan tüm
  eylemler daemon'da** olmalı; Shell yalnız GVolumeMonitor/ekran kilidi/eklenti açma-kapama yapar).
- Hızlı Ayarlar'a ekleme seçeneği: `addExternalIndicator` ile "Ubikit" `QuickMenuToggle`'ı (menüsünde Çöpü boşalt,
  Diskleri çıkar, Gizli dosyalar, Masaüstü simgeleri). Ubikit'in kendi üst bar panelinin "Kontroller" sekmesi (katalog
  `panel_tab: Controls`) zaten bunun yeri; ikisi birden gereksiz → öneri: Kontroller sekmesi + komut çubuğu/çark satırları.
- Risk: düşük-orta; en riskli: ding'i kapatmanın kalıcılığı ve Yaru teması eşlemesi; diskler için meşgul birim hata metni.

### 11.4 `cleaning_mode` → **full**, taraf **shell**

- Kilit: tam ekran `St.Widget` (her monitörde bir aktör ya da `global.stage` boyunda tek aktör, `Main.layoutManager.
  addTopChrome`/`uiGroup` en üst) + `Main.pushModal(overlay, {actionMode: Shell.ActionMode.NONE})`. Etkisi:
  - Tüm tuş olayları Shell aktörüne gelir, hiçbir pencereye ulaşmaz.
  - Shell kısayolları ve **gsd'nin Shell üzerinden kaptığı medya/ses/parlaklık tuşları** eylem modu `NONE` olduğu için
    tetiklenmez (kilit ekranı bile `LOCK_SCREEN` modunu kullanır). Overview/Super, Alt+Tab, çalışma alanı jestleri de
    eylem moduyla süzülür (`SwipeTracker allowedModes`). **Doğrulanmalı**: `overlay-key` (Super) ve dokunmatik yüzey
    jestlerinin `NONE`'da gerçekten susması.
  - Fare: aktör tüm işaretçi olaylarını da alır; Vorssaint'teki "fare çalışır" sözü aslında yalnızca "Kilidi aç" düğmesine
    tıklayabilmek içindir — kaplama zaten tüm ekranı kapladığından pencerelere tıklama Vorssaint'te de pratikte yok
    (tam siyah modda). "Ekranı görünür tut" modunda Vorssaint pencerelere tıklamaya izin veriyor; Shell modalında
    tıklamalar pencerelere geçmez → bu modda **küçük köşe HUD'u + modal** (tıklama yok) ya da `Clutter.Grab` yerine
    yalnızca klavye kapması (bkz. aşağı) gerekir.
- Esc×5: `key-press-event`'te `event.get_key_symbol() === Clutter.KEY_Escape`; otomatik tekrar
  `event.get_flags() & Clutter.EventFlags.FLAG_REPEATED` (Clutter-14 typelib'de `CLUTTER_EVENT_FLAG_REPEATED` var,
  doğrulandı); başka her tuş (değiştiriciler dahil, `key-press` olarak gelir) sıfırlar; 6 s penceresi ve 5 eşik birebir.
  Saf durum makinesi `cleaning/unlock.js` olarak gjs testine çok uygun.
- Delikler (Shell modalı yakalayamaz):
  1. **VT değiştirme** (Ctrl+Alt+F1…F12): mutter'ın yerleşik `switch-to-session-*` bağlamaları maskelenemez; bez değirse
     oturum değişebilir. Vorssaint gibi oturum etkin değilken modu kapatmak (`Main.sessionMode`/logind `Active`
     değişimi) doğru davranış. Ayrıca Ctrl+Alt+Del gsd `logout` bağlamasıdır ve Shell üzerinden geçer → susar.
  2. **Güç düğmesi**: logind→gsd (`power-button-action`), Shell görmez. Seçenek: kilit süresince daemon
     `org.gnome.settings-daemon.plugins.power power-button-action`'ı `'nothing'`'e çekip geri almak — çökme sonrası
     geri yükleme (durum dosyası, `state_file.rs` deseni) şart; ya da hiç dokunmayıp bilgi metni. Öneri: dokunma.
  3. Klavye kısayol inhibitörü olan istemciler (VM, uzak masaüstü) odaktaysa: modal kapma inhibitörden önce gelir,
     sorun beklenmez; doğrulanmalı.
- Erişilebilirlik izni yok, Shell süreç içinde → katalogdaki `NO_PERM` doğru. "Askıya alınan özellikler" listesi Ubikit'te
  yalnız `radial_menu` (Aşama 4 düştüğü için debounce/fare özellikleri yok); modal açıkken Ubikit kısayolları zaten
  eylem modu `NONE` ile tetiklenmez.
- Otomatik kilit (boşta kalma): tuş basımları mutter boşta sayacını sıfırlar; temizlik sırasında ekran kilitlenmez.
  Ekran kilidi devreye girerse (`Main.screenShield` `locked-changed`) mod kapatılmalı.
- Risk: düşük. En riskli: "Ekranı görünür tut" modunun anlamı (bkz. 12.3) ve VT değiştirme.

### 11.5 `radial_menu` → **partial** (klavye tetiği tam; fare yan düğmesi ve 4 parmak dokunma yok), taraf **shell**

- Çizim: St/Clutter ile tam yapılabilir — dilim çipleri `St.Button` (52 px), göbek, vurgulu dilim için `St.DrawingArea`
  (Cairo yay) ya da döndürülmüş aktörler; büyüme/solma `actor.ease({scale_x, scale_y, opacity, duration,
  mode: Clutter.AnimationMode.EASE_OUT_QUAD})`. Geometri (`RadialMenuGeometry`) saf JS modülüne birebir taşınır.
- **Basılı tut / bırak**: kısayol (Shell keybinding, basışta tetiklenir) → `pushModal` → modal aktörde `key-release-event`
  ile kısayolun asıl tuşu ya da değiştiricilerin bırakılması; Shell'in Alt+Tab'ı (`switcherPopup.js`) aynı deseni
  (değiştirici bırakılınca seç) kullanır — hazır örnek. Kapma kurulmadan önce kullanıcı çoktan bıraktıysa
  `global.get_pointer()[2]` maskesi ile kontrol (`_resetNoModsTimeout` benzeri).
- İmleç takibi: modal aktörde `motion-event` (yalnız oturum boyunca).
- **Fare yan düğmesi (8/9) tetiği: yapılamaz.** Wayland'de pencere üzerindeki düğme olayları mutter'dan doğrudan Wayland
  istemcisine gider, Shell sahnesinin `captured-event`'ine uğramaz; uzantıdan küresel düğme kancası yok. Tek yol evdev
  (`input` grubu / uinput) — Aşama 4 ile düşürüldü. **Dört parmak dokunma**: libinput 4 parmak dokunmayı düğmeye
  çevirmez; Shell dokunmatik yüzey jestlerini (`TOUCHPAD_SWIPE/PINCH/HOLD`) alır, 4 parmak "hold" başlayıp hareketsiz
  bitmesi ile yaklaşık taklit mümkün ama GNOME'un kendi 3/4 parmak jestleriyle çakışır → kapsam dışı.
- Eylem türleri:
  - Uygulama: `Shell.AppSystem.lookup_app(id).activate()` (yol yerine `.desktop` kimliği saklanmalı).
  - Dosya/klasör: `Gio.AppInfo.launch_default_for_uri`.
  - Bağlantı: aynı; favicon indirme **daemon'da** ve yalnız kullanıcı isteğiyle (Ubikit "ağ yok" ilkesine tek istisna;
    açıklama metniyle).
  - Kısayola bas: Clutter sanal klavye (`create_virtual_device(KEYBOARD_DEVICE)` + `notify_keyval`), değiştiriciler
    bırakılana kadar bekle (Aşama 5 düz yapıştırmadaki bekleme kodu yeniden kullanılır).
  - Ortam: **MPRIS** — `org.mpris.MediaPlayer2.Player.PlayPause/Next/Previous`; hedef oyuncu = en son çalan (gsd'nin
    medya tuşu mantığı) ya da Shell'in `ui/mpris.js` `MprisSource`'u (bildirim menüsündeki medya kartı). "Şimdi çalan"
    kartı: `Metadata` (`xesam:title`, `xesam:artist`, `xesam:album`, `mpris:artUrl` — `file://` ya da `https://`;
    uzak kapak URL'si **ağ isteği** demektir, yalnız `file://` yüklemek gizlilik açısından daha temiz) + `PlaybackStatus`.
    Alternatif: sanal `XF86AudioPlay` tuşu (gsd yakalar) — MPRIS daha deterministik.
  - Ubikit aracı: D-Bus `Invoke` ya da Shell modüllerine doğrudan çağrı.
  - Hızlı ayar: 11.3'teki yollar.
  - Pencere düzeni: Aşama 3 `window_layout` eylemleri (henüz yok; Aşama 3 bittikten sonra).
  - Alt menü: 2 seviye, 12 öğe sınırları birebir.
- Profiller: her profilin kısayolu dinamik → `grab_accelerator` (11.1). Depolama: daemon'da JSON
  (`~/.config/ubikit/radial-menu.json` ya da GSettings `a{sv}` yerine dosya; özel ikon PNG'leri ayrı dosyalar), ayar
  arayüzü GTK4 (görsel tuval yerine önce liste düzenleyici).
- Ön örnek: **Fly-Pie** (Schneegans) GNOME Shell için işaretleme menüsü (marking menu) eklentisi; `main` dalı GNOME 45+,
  GNOME 46'yı destekliyor; yazar takipçi proje Kando'ya geçiyor. Yani konsept ve Shell içi uygulanabilirlik kanıtlı;
  Ubikit'in değeri Ubikit araçlarına doğrudan erişim.
- Risk: orta. En riskli: basılı tut/bırak zamanlaması (kapma kurulmadan bırakma), dinamik kısayollar, Aşama 3'e bağımlılık.

### 11.6 `scratchpad` → **full**, taraf **both** (GTK4 pencere + daemon depo)

- **Neden Shell değil**: `St.Entry`/`Clutter.Text` çok satıra izin verir ama geri alma (undo), bul, yazım denetimi,
  büyük metinde kaydırma performansı ve IME aday penceresi konumu zayıf; Vorssaint'in "tek ⌘Z ile temizlemeyi geri al",
  "⌘F bul" sözleri St ile karşılanmaz.
- **GTK4/libadwaita penceresi** (Raf penceresiyle aynı süreç ya da ayrı küçük ikili): `GtkTextView` +
  **GtkSourceView 5** (`libgtksourceview-5`, Ubuntu 24.04'te mevcut; undo/redo, `GtkSourceSearchContext` ile bul/sonraki,
  markdown sözdizimi vurgusu) ya da salt `GtkTextView` + kendi geri alma (`GtkTextBuffer` 4.x'te undo yerleşik:
  `enable-undo`). `AdwTabBar`/`AdwTabView` sekmeler (12 sınırı, yeniden adlandırma, kapatma onayı). Markdown önizleme:
  Rust `pulldown-cmark` → `GtkTextTag`'ler ya da Pango markup (`GtkLabel` içinde); ayrı ayrıştırıcı yazmaya gerek yok.
  Kısayollar Ctrl+T/W/F/G/Shift+G (macOS ⌘ → Ctrl). Dışa aktarma: `GtkFileDialog.save` (portal).
- **Yüzer + dışarı tıklayınca kapan**: Shell `MetaWindow`'u bulur, `make_above()`, `stick()` (tüm çalışma alanları),
  görev değiştiriciden gizleme (`skip_taskbar` GTK4'te yok; Shell tarafında `Shell.WindowTracker`'dan süzme gerekir);
  "dışarı tıklama" = pencere odağı kaybedince (`notify::focus-window`) gizle, iğne açıksa gizleme. Konum/boyut hafızası:
  GTK4 kendini konumlandıramaz → Shell `move_resize_frame` ile son konuma koyar (Raf ile aynı). Arka plan saydamlığı:
  GTK4 CSS `background-color: alpha(@window_bg_color, X)` (bulanıklık/"materyal" yok; Wayland'de arkasını bulanıklaştırma
  GNOME 46'da istemciye açık değil).
- **Depo (daemon)**: `~/.local/share/ubikit/scratchpad.json` (0700/0600, atomik yaz + geri oku), aynı şema
  `{pads:[{id,name,text,modified_at}], selected_id}`; "okunamayan belgenin üzerine asla yazma" kuralı, saklama süresi
  açılışta (ya da günlük daemon zamanlayıcısı), 12/40 sınırları Rust'ta saf fonksiyon + birim testi. Pencere her
  düzenlemede 0,8 s debounce ile D-Bus'a `save` gönderir ya da dosyayı kendisi yazar (tek yazar ilkesi: daemon önerilir).
- GNOME'da karşılık: yok (Ubuntu'da "Sticky Notes" kurulu gelmez; GNOME Metin Düzenleyici kaydedilmemiş belgeleri
  oturumlar arası korur ama tam uygulama, yüzer/kısayollu değil). Değer gerçek.
- Risk: orta (pencere yönetimi, odak kaybında gizleme yarışları — Raf'ta öğrenilenler aktarılmalı).

### 11.7 `command_bar` → **partial**, taraf **both** (katalogdaki `SHELL` düzeltilmeli)

- **GNOME'un zaten yaptıkları** (Super'e bas ve yaz = Overview araması; yerelde kurulu arama sağlayıcıları:
  Calculator, Calendar, Characters, Clocks, Nautilus, Settings, Terminal, Seahorse): uygulamalar, Ayarlar panelleri,
  **dosyalar** (Tracker 3.7 dizini, `tracker-miner-fs`), **hesap + birim dönüştürme** (gnome-calculator; dikkat: döviz
  dönüştürmesi için ECB kurlarını **ağdan** indirir), **emoji** (Characters), **dünya saati** (Clocks), terminal
  sekmeleri. Ayrıca **Search Light** eklentisi (GNOME 46 portu "test için hazır") Overview aramasını Spotlight benzeri
  yüzer kutuya taşıyor — yani "yüzer arama kutusu" bile hazır.
- **Ubikit Shell'de yeniden kullanabilir**: Shell'in `ui/remoteSearch.js` `loadRemoteSearchProviders` ile tüm
  `org.gnome.Shell.SearchProvider2` sağlayıcılarına (Calculator, Characters, Nautilus/Tracker, Settings, Clocks)
  komut çubuğundan sorgu atmak mümkün — dosya, emoji, hesap makinesi için kendi motorunu yazmak yerine. Kendi motoru
  istenirse daemon'da Rust (`meval` benzeri ifade ayrıştırıcı, birim tabloları, `chrono-tz`) — hepsi yerel, saf ve test
  edilebilir.
- Kaynak bazında Linux eşlemesi:

  | Kaynak | Linux | Durum |
  |---|---|---|
  | Ubikit eylemleri + "Turn on/off %@" | katalog + `Invoke` | full |
  | Uygulamalar | `Shell.AppSystem.get_default().get_installed()` | full (Overview zaten yapıyor) |
  | **Menü komutları** | GTK4/libadwaita uygulamalarında menü çubuğu yok; dışa açık `org.gtk.Menus` yalnız bazı GtkApplication'larda; AT-SPI ile menü gezmek yavaş ve kırılgan | **none** |
  | Pencereler | `global.display.list_all_windows()`/`Shell.WindowTracker` + `Main.activateWindow` | full (Overview'da yok → değerli) |
  | Uygulamadan çık / yeniden başlat / zorla çık | `Shell.App.request_quit()` / `kill(pid)` (daemon) | full |
  | Ubikit ayar sayfaları / GNOME Ayarlar panelleri | `gnome-control-center <panel>`; panel listesi `/usr/share/applications/gnome-*-panel.desktop` | full |
  | Metin parçaları | `text_snippets` Aşama 4 (düştü) | **none** |
  | Pano geçmişi | Aşama 5 `clipboard_history` | full |
  | Emoji | Characters sağlayıcısı ya da gömülü Unicode ad tablosu (daemon) + Aşama 5 yapıştırıcı | full |
  | Klasörler | XDG kullanıcı dizinleri (`GLib.get_user_special_dir`) | full |
  | Cevaplar | pil/bellek/disk: Ubikit Aşama 2 monitör durumları; tarih/saat yerel | full |
  | Hesap/birim/tarih/renk | daemon Rust ya da Calculator sağlayıcısı | full |
  | **Seçili metin** | Linux'ta seçim = **PRIMARY seçimi**: `St.Clipboard.get_default().get_text(St.ClipboardType.PRIMARY, cb)` — Erişilebilirliksiz, Vorssaint'ten bile kolay. Bazı uygulamalar (bazı Electron/XWayland) PRIMARY'yi güncellemez | full (çoğu uygulama) |
  | Kullanıcı bağlantıları/arama şablonları | `Gio.AppInfo.launch_default_for_uri` | full |
  | Betikler | daemon `std::process::Command` + zaman aşımı + 64 KiB çıktı sınırı + 0,25 s debounce | full (güvenlik notu: yalnız kullanıcının seçtiği yürütülebilir dosya) |
  | Dosyalar | Tracker3 SPARQL (`org.freedesktop.Tracker3.Miner.Files`, `nfo:fileName` FTS) ya da Nautilus arama sağlayıcısı; klasör kapsamı + gizli/yok sayılan süzgeç | full (Tracker kapalıysa yok) |
  | Süreç sonlandır | Aşama 8 `kill_process` | sonra |
  | Güç: uyku/yeniden başlat/kapat/oturumu kapat | logind `Suspend`; `org.gnome.SessionManager.Reboot/Shutdown/Logout` (GNOME kendi onay iletişimini gösterir) | full |
  | Wi-Fi aç/kapa | NetworkManager `WirelessEnabled` | full |
  | Ses/parlaklık argümanlı | Aşama 1 mikser / gsd Power `Screen.Brightness` (Aşama 9 `brightness`) | full |

- Ön yüz: Shell modal (`St.Entry` tek satır IME'yi destekler: Shell'in `InputMethod`'u), sanal liste (`St.ScrollView` +
  yeniden kullanılan satırlar), ⌘ → Ctrl eşlemesi (Ctrl+K eylemler, Ctrl+1..9, Ctrl+P sabitle — Ctrl+P aynı zamanda
  ⌃P "yukarı"; Vorssaint'te ikisi ayrı (⌘P / ⌃P), Linux'ta çakışır → biri seçilmeli). Konum sürükleme: Shell aktörü
  `DND` ya da basit `motion` ile kolay.
- "ABC düzenine geç": `imports.ui.status.keyboard.getInputSourceManager()` ile Latin kaynağı etkinleştirip kapanınca geri
  almak mümkün; Türkçe Q zaten Latin → Ubikit kullanıcısı için düşük değer.
- Sıralama/öğrenme: Vorssaint'in "yazılan sorgu asla saklanmaz, yalnız anahtarlı önek özetleri" modeli Rust'ta HMAC-SHA256
  (anahtar `~/.local/share/ubikit/` 0600) ile birebir; kullanım sayıları ≤200 satır.
- **Gizlilik/ağ**: Vorssaint komut çubuğu ağa çıkmaz; Ubikit de çıkmamalı. gnome-calculator sağlayıcısı kullanılırsa döviz
  sorgusu sağlayıcının kendi ağ erişimini tetikleyebilir → sağlayıcıyı kullanırken bunu not et ya da yalnız kendi motoru.
- Risk: **yüksek kapsam** (en büyük iş). En riskli: performans (her tuşta birden çok kaynak; Shell ana döngüsünü
  bloklamamak → ağır işler daemon'da asenkron), Alt+Space çakışması, Overview ile çakışan değer önerisi.

### 11.8 `wallpaper` → **partial**, taraf **daemon** (+ Shell panel kartı)

- API: `org.gnome.desktop.background` — `picture-uri` (açık), **`picture-uri-dark`** (koyu; ikisi ayrı, Ubuntu varsayılanı
  farklı iki dosya, yerelde doğrulandı), `picture-options` (`zoom` varsayılan; `none, wallpaper, centered, scaled,
  stretched, zoom, spanned`), `primary-color`/`secondary-color`/`color-shading-type`. Ubikit tek resim seçince iki URI'yi de
  yazmalı (yoksa koyu temada eski resim kalır).
- **Ekran başına farklı resim yok**: GNOME 46 tek resmi tüm monitörlere uygular (`spanned` hepsine yayar). Ekran başına
  resim ancak resimleri tek bir geniş görüntüde birleştirip `spanned` yapmakla olur (HydraPaper'ın yöntemi) — kırılgan
  (monitör düzeni değişince yeniden üretilmeli). Vorssaint'in "tüm ekranlar / yalnız imlecin ekranı" seçeneği bu yüzden
  Linux'ta **yalnız "tümü"**dür. "Tüm Spaces" kavramı GNOME'da anlamsız (çalışma alanları ortak arka plan kullanır).
- **Döndürme GNOME'da yerleşik**: `picture-uri` bir slayt gösterisi XML'ine (`<background><starttime>…<static><duration>
  <file>…<transition>…`) işaret edebilir; Ubuntu `/usr/share/backgrounds/contest/noble.xml` ile bunu kutudan sunuyor ve
  Ayarlar → Görünüm'de seçilebiliyor. Ubikit döndürme isterse: daemon kullanıcı klasöründen
  `~/.local/share/ubikit/wallpaper/slideshow.xml` üretir ve URI'ye yazar → **zamanlayıcı yok, boşta maliyet sıfır**
  (Shell'in `GnomeBG` slayt gösterisi motoru geçişleri yapar). Karışık sıra = XML'i karışık sırayla üretmek.
- Galeri kaynakları: sistem (`/usr/share/backgrounds` + `/usr/share/gnome-background-properties/*.xml` — ad, açık/koyu
  çiftleri (`filename`/`filename-dark`), slayt gösterileri) ve kullanıcı (`~/.local/share/backgrounds` — GNOME Ayarlar
  "Resim Ekle" buraya kopyalar — + Ubikit'e eklenen klasörler). Kullanıcı galerisini Ayarlar'da da göstermek için
  `~/.local/share/gnome-background-properties/ubikit.xml` yazılabilir (resmî, kullanıcı düzeyi).
- **Ubuntu'nun zaten yaptığı**: Ayarlar → Görünüm, açık/koyu önizlemeli galeri, "Resim Ekle", slayt gösterisi, Dosyalar'da
  sağ tık "Arka Plan Olarak Ayarla". Vorssaint'in temel vaadi ("Sistem Ayarları'nı açmadan seç") Ubikit'te yalnızca
  "üst bar panelinden hızlı seç + kendi klasörlerin" kazancı.
- Kilit ekranı: GNOME 46 kilit ekranı masaüstü arka planının bulanık hâlini kullanır; `org.gnome.desktop.screensaver
  picture-uri` Ubuntu'da hâlâ var ama GNOME 46 kilit ekranının bunu okuyup okumadığı **doğrulanmalı**.
- Küçük resimler: daemon `gdk-pixbuf`/`image` crate ile 160 px önbellek (`~/.cache/ubikit/wallpaper-thumbs/`) ya da
  freedesktop küçük resim önbelleği (`~/.cache/thumbnails/normal`, Nautilus'un ürettiği) okunur.
- Risk: düşük. En riskli: kapsam kararı (döndürme yeni bir özellik mi), çok monitör beklentisi.

### 11.9 Özet tablo

| Ubikit id | Destek | Taraf | GNOME/Ubuntu zaten yapıyor mu? | En riskli kısım |
|---|---|---|---|---|
| `quick_launcher` | full | shell | Hayır (Ubikit paneli Araçlar sekmesi benzer içerik) | Sürükle-bırak sıralama; içte barındırılan araçların karşılığı |
| `quick_toggles` | partial | both (gsettings yazanlar daemon) | **Kısmen**: Koyu stil, klavye ışığı, kilit, Wi-Fi/BT/Gece ışığı var | Ubuntu Yaru tema eşlemesi; ding'i kapatmanın kalıcılığı |
| `cleaning_mode` | full | shell | Hayır | VT değiştirme/güç düğmesi delikleri; "ekranı görünür tut" anlamı |
| `radial_menu` | partial (yan düğme / 4 parmak yok) | shell | Hayır (Fly-Pie eklentisi var) | Basılı tut/bırak zamanlaması; dinamik kısayollar; Aşama 3 bağımlılığı |
| `scratchpad` | full | both (GTK4 + daemon) | Hayır | Yüzer GTK4 pencere yönetimi (Raf dersleri) |
| `command_bar` | partial (menüler + parçalar yok) | **both** (katalogda SHELL) | **Büyük ölçüde** (Overview araması + sağlayıcılar; Search Light) | Kapsam/performans; Alt+Space çakışması |
| `wallpaper` | partial (ekran başına yok) | daemon (+ Shell kartı) | **Büyük ölçüde** (Ayarlar → Görünüm, slayt gösterisi) | Kapsam kararı; açık/koyu çift URI |

---

## 12. Öneri

### 12.1 Kapsam ve görev bölümü (Aşama 6)

Öncelik sırası "GNOME'da olmayan + küçük risk" önce:

1. **6.0 Shell yüzey iskeleti**: Aşama 5 pano hızlı penceresindeki modal deseni ortak modüle çıkar
   (`ui/modal-surface.js`: pushModal + kapma doğrulama + dışarı tıklama + Esc + ekran seçimi + IME koruması) ve
   `grab_accelerator` tabanlı **dinamik kısayol** yardımcısı (çark profilleri ve ileride komut çubuğu satırları için).
2. **6.1 `cleaning_mode`** (en küçük dikey dilim, sıfır daemon): modal kaplama, Esc×5 saf durum makinesi (gjs testli),
   "ekranı görünür tut" HUD'u, oturum/kilit değişiminde otomatik bırakma. Panel Araçlar kutucuğu.
3. **6.2 `quick_toggles`**: daemon eylemleri (çöp boşalt — onaylı, gizli dosyalar, Wi-Fi/gece ışığı/RE gsettings),
   Shell eylemleri (disk çıkar GVolumeMonitor, kilit, ekranı kapat, ding). Kontroller sekmesinde satırlar; GNOME'da olan
   satırlar varsayılan gizli. `connected_devices` ile disk listesi birleşimi.
4. **6.3 `quick_launcher`**: modal ızgara + 1-9 + gizle/geri ekle + satır içi seçenekler (sıralama: önce düğmeyle).
   6.1/6.2/mevcut araçları ve 6.4/6.5'i açar.
5. **6.4 `scratchpad`**: daemon depo (Rust saf model + testler: 12/40 sınırları, saklama, okunamayan dosyayı koruma) →
   GTK4 pencere (AdwTabView + GtkSourceView, Ctrl+T/W/F/G, biçim işaretleri, Markdown önizleme, `.txt` dışa aktarma) →
   Shell pencere yönetimi (üstte tut, odak kaybında gizle, iğne, konum hafızası).
6. **6.5 `radial_menu`**: önce tek profil + klavye tetiği + 3 açılma davranışı + eylem türleri (uygulama, dosya,
   bağlantı, kısayol, Ubikit aracı, hızlı ayar, MPRIS medya, alt menü); sonra profiller ve "Şimdi çalan" kartı; pencere
   düzeni eylemleri Aşama 3 tamamlanınca. Ayar arayüzü önce liste.
7. **6.6 `command_bar`** (kendi alt planı olmalı, en büyük iş): MVP = Ubikit eylemleri + otomatik aç/kapa satırları +
   pencereler + uygulamalar + seçim (PRIMARY) + pano + hesap/birim/tarih (daemon) + kullanım sıralaması + onay/argüman
   modları. Sonra: bağlantılar/betikler, dosyalar (Tracker), emoji, takma ad/sabitle/gizle, satır kısayolları.
   Menü komutları ve metin parçaları kapsam dışı.
8. **6.7 `wallpaper`**: daemon (`picture-uri` + `picture-uri-dark` birlikte, galeri tarama, küçük resim önbelleği) + üst
   bar kartı (filtre, 3 sütun, 24/sayfa); isteğe bağlı döndürme = slayt gösterisi XML üretimi.
9. **Katalog düzeltmeleri**: `command_bar` → `BOTH`; `command_bar` açıklamasından "snippets" çıkarılmalı (Aşama 4
   düştü); `wallpaper` açıklamasındaki "rotate" ya kaldırılmalı ya da 12.3 kararına göre korunmalı; `radial_menu`
   `support` → `Partial` (yan düğme/dokunma yok); `quick_toggles` → `Partial` (GNOME'da olanlar tekrar edilmez);
   `command_bar` → `Partial`; `wallpaper` → `Partial`.

### 12.2 GNOME/Ubuntu'nun büyük ölçüde zaten karşıladıkları (atlanabilir adaylar)

- **`wallpaper`**: Ayarlar → Görünüm (açık/koyu önizlemeli galeri, Resim Ekle, Ubuntu slayt gösterisi = döndürme),
  Dosyalar'da "Arka Plan Olarak Ayarla". Ubikit'in tek ek değeri üst bar panelinden hızlı seçim + klasör → slayt gösterisi.
- **`command_bar`**: Super + yaz (Overview araması) uygulamalar, Ayarlar panelleri, dosyalar, hesap/birim, emoji, dünya
  saati veriyor; Spotlight tarzı yüzer kutu için Search Light eklentisi var. Ubikit'e özgü değer: Ubikit eylemleri,
  pencereler, seçili metin eylemleri, kullanıcı bağlantıları/betikleri, sıklık öğrenmesi.
- **`quick_toggles`'ın yarısı**: Koyu stil, Klavye arka ışığı, Kilitle, Wi-Fi, Bluetooth, Gece ışığı, Uçak modu GNOME Hızlı
  Ayarlar'da; Rahatsız etmeyin bildirim menüsünde. Gizli dosyalar Ctrl+H ile Nautilus'ta. Kalan net değer: çöpü boşalt,
  tüm diskleri çıkar, masaüstü simgeleri, ekranı kapat.

### 12.3 Kullanıcıya açık sorular (ürün kararları)

1. **Atlanacaklar**: `wallpaper` ve/veya `command_bar` tamamen atlansın mı (Aşama 4 gibi "Planlanmadı"), yoksa küçültülmüş
   kapsamla mı yapılsın (wallpaper = üst bar hızlı seçici; command_bar = Ubikit eylemleri + pencereler + seçim + hesap)?
2. **Duvar kağıdı döndürme**: Vorssaint'te yok ama katalog açıklamasında var. GNOME slayt gösterisi XML'i ile (zamanlayıcısız)
   eklensin mi, yoksa açıklamadan "rotate" mi çıkarılsın?
3. **Komut çubuğu kısayolu**: Vorssaint'in Alt+Space'i GNOME'un pencere menüsü kısayolu. Devralınsın mı (Super+V
   devralmasındaki gibi), yoksa çakışmasız bir kombinasyon mu (ör. `<Control><Alt><Super>space` ise dairesel menüye
   önerildi; komut çubuğu için `<Super>slash` / `<Control>space`)? Varsayılan açık mı kapalı mı (Vorssaint: kapalı)?
4. **Komut çubuğu motoru**: GNOME'un mevcut arama sağlayıcılarını (Calculator, Characters, Nautilus/Tracker) yeniden
   kullanmak mı (az kod, ama gnome-calculator döviz için ağa çıkabilir ve sonuç biçimi bizde değil), yoksa daemon'da kendi
   yerel motoru mu (Vorssaint gibi "asla ağ yok")?
5. **Hızlı ayarlarda GNOME'da olanlar**: Koyu mod/kilit/klavye ışığı Ubikit Kontroller sekmesinde de görünsün mü (Vorssaint
   gibi tek yerde her şey) yoksa yalnız komut çubuğu/çark satırı olarak mı? GNOME Hızlı Ayarlar menüsüne ayrıca bir
   "Ubikit" toggle'ı eklensin mi?
6. **Masaüstü simgelerini gizle**: Ubuntu'nun ding eklentisini kapatıp açmak kabul edilebilir mi (kullanıcının eklenti
   listesini değiştirir), yoksa bu eylem düşürülsün mü?
7. **Temizlik modu "Ekranı görünür tut"**: Linux'ta modal kapma fare tıklamalarını da pencerelerden keser. Bu modda
   ekran görünsün ama tıklamalar da kilitli olsun mu (daha güvenli), yoksa bu seçenek düşürülsün mü?
8. **Dairesel menü**: fare yan düğmesi ve dört parmak dokunma tetikleri Wayland'de yapılamıyor; yalnız klavye kısayoluyla
   kabul mü? İlk sürümde profiller (çoklu çark) gerekli mi, yoksa tek çark yeterli mi?
9. **Karalama defteri penceresi**: GTK4 yüzer pencere (undo/bul/IME sağlam, Raf gibi ayrı süreç) önerisi uygun mu, yoksa
   daha hafif ama özellikleri kısıtlı Shell içi düzenleyici mi tercih edilir?
10. **Terim**: "Temizlik modu" mu "Temizleme modu" mu (Vorssaint TR: "Temizleme Modu"); "Hızlı ayarlar" mı "Hızlı eylemler"
    mi (Vorssaint TR: "Hızlı eylemler"; GNOME'un "Hızlı Ayarlar" menüsüyle karışabilir)?

---

Web kaynakları:
[Fly-Pie (GNOME 45+ dalı, Kando notu)](https://awesome.ecosyste.ms/projects/github.com%2FSchneegans%2FFly-Pie),
[Debian Fly-Pie GNOME 46 meta verisi](https://salsa.debian.org/debian/gnome-shell-extension-flypie/-/merge_requests/1),
[Search Light eklentisi](https://github.com/icedman/search-light),
[Ubuntu Handbook: Search Light 24.04](https://ubuntuhandbook.org/index.php/2022/11/macos-spotlight-search-ubuntu/),
[OMG! Ubuntu: Search Light](https://omgubuntu.co.uk/2022/11/search-light-gnome-extenson-macos-spotlight-linux).
Yerel doğrulamalar: `gnome-shell --version` (46.0), `gsettings` (background, wm.keybindings, ding, FileChooser,
nautilus.preferences describe), `gresource extract /usr/lib/gnome-shell/libshell-14.so` (`ui/status/darkMode.js`,
`ui/panel.js`, `ui/quickSettings.js`, `ui/main.js`), `strings Clutter-14.typelib` (`CLUTTER_EVENT_FLAG_REPEATED`),
`/usr/share/gnome-shell/search-providers/`, `/usr/share/backgrounds/contest/noble.xml`.

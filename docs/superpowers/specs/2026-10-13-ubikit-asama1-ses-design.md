# Ubikit — Aşama 1 (Ses) Tasarımı

- **Tarih:** 2026-10-13
- **Durum:** Onaylandı (kullanıcı önerilen seçimleri önceden onayladı; kararlar §15'te)
- **Önceki aşama:** [Aşama 0 tasarımı](2026-10-12-ubikit-asama0-design.md) — mimari, kurallar, D-Bus API ve ayar modeli
  aynen geçerlidir; bu doküman yalnızca eklemeleri ve değişiklikleri tanımlar.
- **Davranış kaynağı:** [Vorssaint ses araştırması](../../research/vorssaint-sound.md) (Swift kaynaklarına atıflarla).
  Bu dokümanda `R§n` o araştırmanın bölüm numarasıdır.
- **Hedef:** Ubuntu 24.04, GNOME Shell 46, Wayland, PipeWire 1.0.5 + pipewire-pulse + WirePlumber 0.4.17
  (bu makinede doğrulandı).
- **İlke:** Orijinale en yakın sürüm. Vorssaint'in seçenek gruplaması, varsayılanları, aralıkları ve kuralları
  korunur; Linux'ta karşılığı olmayan veya gereksiz olan her sapma §15'te tek satır gerekçeyle kayıtlıdır.

## 1. Amaç ve kapsam

Aşama 1, katalogdaki dört ses özelliğini kurulabilir hâle getirir:

| Katalog id | Vorssaint id | Ne yapar |
|---|---|---|
| `mixer` | `mixer` | Uygulama başına ses (%0–200), sessize alma, uygulama başına çıkış, sabitleme/sıralama/gizleme, etkin olmayanları gizleme, sistem çıkışı ve mikrofon seçimi + seviyeleri, tercih edilen mikrofon, kulaklık koruması |
| `sound_output_switcher` | `soundOutputSwitcher` | Kısayolla seçili çıkışlar arasında döngü |
| `audio_priority` | `audioPriority` | Çıkış ve mikrofon öncelik listeleri, bağlan/ayrıl olaylarında otomatik geçiş |
| `mic_mute` | `micMute` | Tüm mikrofonları tek tıkla/kısayolla sessize alma, üst bar göstergesi, yeniden dayatma, geri yükleme |

Ayrıca §2'deki Aşama 0 devir işleri bu aşamanın ilk bölümü olarak yapılır.

### Kapsam dışı (Aşama 1)

- `music_block` (`support = none`, değişmez).
- **Boost sınırlayıcı (limiter):** PipeWire 1.0.5'in `filter-chain` yerleşik düğümlerinde limiter yoktur;
  LADSPA limiter eklentileri (ör. `swh-plugins` `fast_lookahead_limiter`) bu makinede kurulu değildir
  (`/usr/lib/ladspa` yok). Uygulama başına sanal sink + filtre zinciri yönetimi de ayrı bir proje
  büyüklüğündedir. Bu yüzden %100 üstü kazanç **sınırlayıcısız** uygulanır; yüksek seviyeli pasajlarda
  kırpılma olabilir. Arayüz bunu Vorssaint'teki gibi amber renk + şimşek simgesiyle belirtir. (Karar D9.)
- "Sistem sesleri" çıkış seçici (macOS'un ayrı uyarı cihazı kavramı; GNOME'da karşılığı yok).
- "Daha ince ses adımları" (macOS medya tuşu yakalama; GNOME'da `<Shift>`+ses tuşu zaten yerleşik).
- Finder satırı (`mixerShowFinder`), "kendi sesini yöneten uygulamalar" (Zoom/DAW bypass listesi),
  AirPlay girdisi, çok kanallı çıkış seviye telafisi, Dynamic Island ses HUD'u (`notchVolume`) — hepsi
  macOS'a özgü sorunların çözümüdür.
- Paneldeki sürükle-bırak sıralama (panelde Vorssaint'in erişilebilirlik eylemleri "Yukarı/Aşağı taşı"
  vardır; sürükle-bırak ayarlar uygulamasındadır — D14).
- Panel/menü görünürlük tercihleri (`monitorShowMixer`, `panelUtilityMicMute`): Ubikit'te bir özelliğin
  panelde görünmemesinin yolu onu kaldırmaktır.
- Kayıt akışları (source-output) için uygulama başına seviye — Vorssaint'te de yok.
- GNOME dışı masaüstleri; saf PulseAudio sunucusu (protokol düzeyinde çalışması beklenir, test edilmez).

## 2. Aşama 0 devir işleri (ilk bölüm)

1. **Başlatıcı (launcher.rs):**
   - `systemd-run` kapsam adı XDG biçiminde verilir:
     `--unit=app-io.github.furkan.Ubikit-<RANDOM>.scope`; `<RANDOM>` = `glib::random_int()` → 8 haneli
     küçük harf onaltılık (her açılışta yeni; `-` içermez, böylece XDG ayrıştırması belirsizleşmez).
     Dilim verilmez: `systemd-run --user --scope` varsayılan olarak `app.slice`'a koyar
     (bu makinede `app-graphical.slice` yok; GNOME'un kendi kapsamları da `app.slice` altında).
   - Çocuk süreci bekleyen iş parçacığı, sıfırdan farklı çıkış kodunu
     `tracing::warn!("ubikit-settings exited with {status}")` ile günlüğe yazar (sinyalle ölüm dahil).
     Yedek olarak doğrudan başlatma yapılmaz (çift pencere riskine karşı); yalnızca `systemd-run` hiç
     bulunamazsa mevcut yedek yol kalır.
2. **uninstall.sh:** servis durdurulduktan sonra `pkill -x ubikit-settings || true`; `--purge` ayrıca
   `${XDG_STATE_HOME:-$HOME/.local/state}/ubikit` dizinini siler (Aşama 1 durum dosyası, §6.4).
3. **API kenarında çeviri:** `RuntimeError`'a `UnknownAction(String)` ve `UnknownPreset(String)` eklenir;
   çalışma zamanının kendi ürettiği İngilizce metinler (`unknown action: …`, `unknown preset: …`) bu
   varyantlara taşınır ve `api.rs::runtime_message` içinde `gettext` + `fill` ile çevrilir.
   `Settings(SettingsError)` → `"Ayar kaydedilemedi: {}"`. `api.rs`'teki
   `"arguments are not valid JSON: {}"` `gettext`'e alınır. Özelliklerin ürettiği `InvalidArgs`/`Failed`
   metinleri **oluşturuldukları yerde** çevrilir (Keep Awake'in `"{} must be a non-negative integer"` ve
   `"{} must be at most {}"` metinleri dahil). Kural: D-Bus'tan çıkan her hata metni çevrilmiş olmalıdır;
   `api.rs` testleri tüm `RuntimeError` varyantlarını kapsar.
4. **Panel "yükleniyor" durumu:** `buildPanelModel`'e `health.loading` eklenir. İstemci ilk katalog
   gelene veya ilk hata alınana kadar `loading = true` bildirir; model `{kind: 'loading'}` döner ve panel
   tek satır "Yükleniyor…" gösterir. "Ubikit servisi çalışmıyor" yalnızca gerçek hata/sahip kaybında görünür.
5. **Aşama 0 spec metni düzeltmeleri** (bu commit'te yapılır):
   - Eklenti servisle **yalnızca D-Bus** üzerinden konuşur; GSettings'e tek erişimi, Aşama 1'den itibaren
     `Main.wm.addKeybinding`'e kısayol anahtarını vermektir (§9.6). Mimari çizimindeki "GSettings (okur)"
     oku buna göre açıklanır.
   - `last-preset` ön ayarın **kimliğini** saklar (liste değil).
   - Eklenti şemaları kendi `schemas/` dizinine derlenmez; `Extension.getSettings()` varsayılan şema
     kaynağına düşer (`~/.local/share/glib-2.0/schemas` veya `/usr/share/glib-2.0/schemas`).
6. **Ön ayar önerisi (Aşama 0'da "Aşama 1+" diye ertelenmişti):**
   - Kök şemaya `preset-offered (as, [])` eklenir: son ön ayardan önerilmiş veya kurulmuş özellikler.
   - `ApplyPreset`, ön ayarın o an uygulanmış özelliklerini `preset-offered`'a yazar.
   - Ayarlar uygulaması Özellik Merkezi'nin üstünde `Adw.Banner` gösterir:
     bekleyen = `presets[last-preset].features ∩ implemented − installed − preset-offered`. Metin:
     "Ön ayarınıza yeni özellikler eklendi: {adlar}" + "Kur" / "Şimdi değil". "Kur" her biri için
     `SetInstalled(id, true)` çağırır; iki düğme de bekleyenleri `preset-offered`'a ekler (ayarlar uygulaması
     bu anahtarı doğrudan yazar; `installed-features` yalnızca ubikitd yazar kuralı korunur).
   - `essential` ön ayarı Vorssaint'in varsayılan kurulu ses setine eşitlenir: `mixer`'a ek olarak
     `sound_output_switcher` ve `mic_mute` eklenir (`audio_priority` Vorssaint'te de varsayılan değil).
     Açıklaması: "Ses mikseri, çıkış değiştirici, mikrofon sessize alma, Keep Awake ve sistem izleyici."

## 3. Katalog değişiklikleri

ID'ler değişmez. Ad/açıklama/yan/sekme düzeltmeleri Vorssaint'in hub metinlerine (R§7) hizalanır:

| id | `side` | `panel_tab` | Ad | Açıklama | `implemented` |
|---|---|---|---|---|---|
| `mixer` | daemon | mixer | Volume Mixer / Ses Mikseri | Per-app volume, pinning and custom order. / Uygulama başına ses, sabitleme ve özel sıralama. | **true** |
| `sound_output_switcher` | **both** | mixer | Output Switcher / Çıkış Değiştirici | Cycle sound outputs with a shortcut. / Ses çıkışları arasında kısayolla geçin. | **true** |
| `audio_priority` | daemon | mixer | Audio Device Priority / Ses Cihazı Önceliği | Automatically use your preferred audio devices. / Tercih ettiğiniz ses cihazlarını otomatik kullanın. | **true** |
| `mic_mute` | **both** | **controls** | Mute Microphone / Mikrofonu Sessize Al | Mute the microphone from anywhere. / Mikrofonu her yerden sessize alın. | **true** |
| `music_block` | daemon | — | (değişmez) | (değişmez) | false |

- `side = both`: kısayol GNOME Shell eklentisinde çalışır (Wayland uygulama düzeyi tuş yakalamaya izin vermez).
- `mic_mute` → `controls`: Vorssaint'te bir "Hızlı geçiş" kutucuğudur; Ubikit'te Keep Awake ile aynı
  sekmede durur (Vorssaint'te Keep Awake de bir hızlı geçiş kutucuğudur).
- Mevcut `audio_priority` adı ("Per App Output") ve `mic_mute` adı ("Microphone Tools") yanlıştı:
  uygulama başına çıkış ve tercih edilen mikrofon Vorssaint'te `mixer`'ın parçasıdır (R§0).
- Hepsi `energy = idle` (olay güdümlü, yoklama yok), izin gerektirmez.
- Katalog testi `only_keep_awake_is_implemented_in_phase_zero` →
  `implemented_set_matches_phase_one` (`keep_awake, mixer, sound_output_switcher, audio_priority, mic_mute`).

## 4. Vorssaint → Ubikit davranış eşlemesi

Tablolarda "GSettings" sütunu §6'daki anahtarları gösterir. Ölçek tanımları §7.5'tedir:
**kazanç** (uygulama satırı, doğrusal genlik, 1.0 = %100) ve **seviye** (sistem çıkışı/mikrofon, GNOME'un
kübik ölçeği, 1.0 = %100).

### 4.1 `mixer` (R§1, R§3, R§4.3)

| Vorssaint seçeneği / kuralı | Varsayılan / aralık (Vorssaint) | Ubikit karşılığı | GSettings |
|---|---|---|---|
| `appVolumes` uygulama başına kazanç | yok; 0…2; birlik (\|v−1\| < 0.005) silinir; sonlu değil → 1 | Aynı; satır %0–200, sürgü sürekli, yazılan değer [0,200]'e kırpılır | `app-volumes (s)` |
| `appOutputDevices` uygulama başına çıkış | yok; UID ≤512, kontrol karakteri yok | Aynı; cihaz kimliği = PA sink adı | `app-outputs (s)` |
| `mixerHideInactiveApps` | false | Aynı kural (§5.1.4) | `hide-inactive-apps (b)` |
| `mixerHiddenApps` `{id: ad}` | yok | Aynı | `hidden-apps (s)` |
| `mixerAppArrangement` `{"order","pinned"}` | "" | Aynı algoritma (§5.1.5) | `arrangement (s)` |
| `mixerLowerVolumeOnHeadphonesDisconnect` | false | Aynı | `lower-volume-on-headphones-disconnect (b)` |
| `mixerHeadphonesDisconnectVolumePercent` | 25; [10,100]; arayüz adımı 5 | Aynı (seviye ölçeğinde) | `headphones-disconnect-volume-percent (u)` |
| `preferredInputDevice` | yok ("Varsayılan") | Aynı; kimlik = PA source adı | `preferred-input (s)` |
| Sistem çıkışı seçici + sürgü | %0–100 | Varsayılan sink + seviyesi %0–100 | — |
| Mikrofon seçici + seviye | %0–100; mic_mute sessizken devre dışı | Aynı | — |
| Satır sessiz düğmesi = kazanç 0 | `lastAudibleVolume` oturumluk, yoksa 1.0 | Aynı (+ PA akış sessizliği de "sessiz" sayılır, §5.1.3) | — |
| "%100'e sıfırla" | tam %100'de gizli | Aynı | — |
| Boost görünümü | >%100: amber + şimşek | Aynı; sınırlayıcı yok (D9) | — |
| Yüzde etiketi düzenleme | tıkla → alan; Return/odak kaybı onaylar, Esc iptal, geçersiz → bip | Aynı (§9.2.4) | — |
| Kalıcılık | id (bundle) yoksa ad; ad yoksa oturumluk | `application.id` → `application.process.binary` → `application.name` → oturumluk (§5.1.1) | — |
| Listelenen uygulamalar | ses bağlantısı tutan her GUI uygulaması | Sink-input'u olan her uygulama; olay sesleri ve sistem akışları hariç (§5.1.1) | — |
| Yeşil nokta | `isRunningOutput` | Akış `corked = false` | — |
| Varsayılan sıralama | ada göre (büyük/küçük harf duyarsız), eşitlikte id | Aynı | — |
| Gizli uygulama hiç dokunulmaz | — | Aynı; gizlerken canlı akışlar %100 + varsayılan hedefe döndürülür (D11) | — |
| Dokunma kuralı (`rowMayBeTapped`) | yalnızca ≠%100 veya rota varsa | Aynı; açık rota varsayılanla aynı olsa da uygulanır | — |
| Sistem çıkışını elle değiştirme | tüm rotalar silinir, sesler korunur; başarısızsa hiçbir şey değişmez | Aynı | `app-outputs` → `{}` |
| Öncelik kaynaklı geçiş | rotalar korunur | Aynı | — |
| Rota cihazı yok | rota saklanır; "Çıkış kullanılamıyor" + "Bu cihaz geri gelene kadar varsayılan kullanılıyor." | Aynı; cihaz dönünce akış geri taşınır | — |
| Kulaklık koruması | R§3 kuralları | Aynı (§5.1.7), kulaklık tespiti port türü + form faktörü + ad sezgisi | — |
| Tercih edilen mikrofon | R§4.3 | Aynı (§5.1.8) | — |
| Seçenekler açılırı | Hide inactive · Headphone · Finer steps · Switcher · Priority · "Apps in the list" | Aynı sıra; "Finer steps" yok (§1) | — |
| `mixerShowFinder`, `preciseVolumeRollerEnabled`, `monitorShowMixer`, `notchVolume`, "System sounds" | — | Taşınmaz (§1) | — |

### 4.2 `sound_output_switcher` (R§2)

| Vorssaint | Varsayılan | Ubikit | GSettings |
|---|---|---|---|
| `soundOutputSwitcherEnabled` "Switch outputs with shortcut" | false | Aynı (özelliğin `enabled` anahtarından ayrı, D5) | `shortcut-enabled (b)` |
| `soundOutputSwitcherShortcut` | Ctrl+Opt+Cmd+S | `<Control><Alt><Super>s` | `ubikit-output-switcher-shortcut (as)` |
| `soundOutputSwitcherDeviceUIDs` "Outputs in cycle" | yok | Sıralı sink adları; tekrarsız, kırpılmış | `devices (as)` |
| Boş seçimle açınca geçerli çıkış seçilir | — | Aynı | — |
| Döngü kuralları (R§2.3) | seçim sırası, sarma, ilk adaya düşme, tek seçili = başarılı no-op, hiçbiri yok = hata | Aynı (§5.2) | — |
| Geçiş "evrensel"dir | rotaları siler, sesleri korur | Aynı | `mixer/app-outputs` → `{}` |
| Kısayol reddi | "macOS rejected this shortcut…" | "Sistem bu kısayolu reddetti. Başka bir tane seçin." | — |
| Geri bildirim | HUD yok (Island cihaz uyarısı ayrı) | GNOME OSD: cihaz adı (D12) | — |

### 4.3 `audio_priority` (R§5)

| Vorssaint | Varsayılan / aralık | Ubikit | GSettings |
|---|---|---|---|
| `audioPriorityOutputEnabled` | true | Aynı | `output-enabled (b)` |
| `audioPriorityInputEnabled` | true | Aynı | `input-enabled (b)` |
| `audioPriorityOutputUIDs` | [] ; tekrarsız, en çok 64 | Aynı | `output-devices (as)` |
| `audioPriorityInputUIDs` | [] ; en çok 64 | Aynı | `input-devices (as)` |
| `audioPriorityDeviceNames` | {} ; listelerde olmayanlar budanır | Aynı | `device-names (s)` |
| Tetik | yalnızca uygunluk değişimi / liste düzenleme / anahtar açma | Aynı | — |
| İlk görülen küme = taban çizgisi | — | Aynı (başlangıçta ve her yeniden bağlanmada) | — |
| Olay gecikmesi | 0.25 s | 250 ms | — |
| Yeni cihaz yerleşimi | 2 s bekle; geçerliyse ilk, değilse ilk sanalın üstü, sanalsa son | Aynı | — |
| Boş liste tohumu | geçerli → yerleşik → donanım → sanal | Aynı (katman tanımı §5.3.1) | — |
| Çıkış geçişi rotaları silmez | — | Aynı | — |
| Giriş önceliği açıkken tercih edilen mikrofon uykuda | — | Aynı (`mixer` ayarlardan okur) | — |

### 4.4 `mic_mute` (R§4.1–4.2)

| Vorssaint | Varsayılan | Ubikit | Saklama |
|---|---|---|---|
| `micMuteShortcutEnabled` | false | Aynı | `shortcut-enabled (b)` |
| `micMuteShortcut` | Ctrl+Opt+Cmd+M | `<Control><Alt><Super>m` | `ubikit-mic-mute-shortcut (as)` |
| `micMuteMenuBarIndicator` | **true** | Aynı ("Sessizdeyken üst barda göster") | `show-indicator (b)` |
| `micMuteActive` (yeniden başlatmada kalır) | false | Aynı | durum dosyası (D7) |
| `micMuteMutedDevices` (sahiplenilenler) | yok | Aynı; "yok" ile "boş liste" ayrımı korunur | durum dosyası |
| `micMuteSavedVolume(s)`, kanal seviyeleri | 0.75 yedek | **Gerekmez**: PA'da her source'un sessiz anahtarı vardır, seviye hiç değiştirilmez (D8) | — |
| Tüm girişler sessize alınır | — | Tüm source'lar, monitörler hariç | — |
| Zaten sessiz olan sahiplenilmez | — | Aynı | — |
| Yeniden dayatma | cihaz listesi / varsayılan giriş değişince | Aynı + Linux eki: harici sessiz kaldırma kuralı (§5.4.3, D13) | — |
| Kapatma/çıkışta serbest bırakma | — | Aynı; servis kapanışında `muted` korunur (§5.4.4) | — |
| Kısmi hata HUD'u | "Some microphones could not be muted" / "…are still muted" | Aynı (OSD) | — |
| Hızlı geçiş kutucuğu | "Mute microphone"/"Unmute microphone" | Kontroller sekmesinde satır | — |
| `panelUtilityMicMute` | true | Taşınmaz (§1) | — |

## 5. Davranış kuralları

Tüm saf kurallar `ubikit-core::sound` modüllerinde, ses sunucusundan bağımsız fonksiyonlar olarak
yazılır ve Vorssaint testlerinin karşılıklarıyla birim testine tabidir (§13.1).

### 5.1 Mixer

#### 5.1.1 Akışlar, uygulamalar ve kimlik

- **Listelenebilir akış** (`sound::apps::is_listable(props, own_pid)`): bir sink-input listelenir, ancak
  şunlar **hariç**: `media.role` = `event` (büyük/küçük duyarsız) veya `event.id` özelliği olan akışlar
  (sistem/olay sesleri); `application.process.id` = ubikitd PID'i; `application.process.binary` ∈
  {`pipewire`, `wireplumber`}; `node.virtual = true`; `stream.is-loopback = true`.
- **Uygulama anahtarı** (`app_key(props)`): sırasıyla `application.id`, `application.process.binary`,
  `application.name`; her aday kırpılır, boşsa / 512 karakterden uzunsa / kontrol karakteri içeriyorsa
  atlanır. Hiçbiri yoksa satır anahtarı `stream:<index>` olur ve **kalıcı değildir**: oturum boyunca
  ayarlanabilir, hiçbir şey kaydetmez; sabitlenemez, gizlenemez, taşınamaz.
- **Satır = anahtar.** Aynı anahtarlı tüm akışlar (Firefox'un birden çok sekmesi, aynı ikilinin iki
  süreci) tek satırdır; satıra yapılan her işlem tüm akışlarına uygulanır (D10).
- **Görünen ad:** `application.name` → `application.process.binary` → `media.name` →
  "Bilinmeyen uygulama". **Simge:** `application.icon_name` (eklenti ve ayarlar uygulaması ayrıca
  masaüstü dosyasından simge arar, §9.2.2).
- **Çalıyor:** satırdaki akışlardan en az biri `corked = false`.
- **Satır sesi:** kayıtlı kazanç varsa o; yoksa satırdaki akışların en büyük kanal kazancı.
- Satır, uygulamanın son akışı kapanınca kaybolur (Linux'ta akış yalnızca açıkken vardır; Vorssaint
  sessiz ama bağlı uygulamaları da gösterir — bilinen fark, §15).

#### 5.1.2 Kazancı ve rotayı uygulama (dokunma kuralı)

`desired_gain(key)` = gizli → yok; kayıtlı kazanç → onu; aksi → yok.
`desired_target(key)` = gizli → yok; kayıtlı rota **ve** cihaz mevcut → o sink; aksi → yok.

- **Yeni akış** (ilk kez görülen sink-input): `desired_gain` varsa kazanç yazılır; `desired_target` varsa
  ve akış başka sink'teyse taşınır (rota varsayılanla aynı olsa bile taşınır — Vorssaint kuralı).
  Bir şey uygulandıysa akış "dokunulmuş" (`touched`) kümesine eklenir. İkisi de yoksa akışa **hiç
  dokunulmaz**.
- **Sink geri gelince:** rotası o sink olan uygulamaların akışları oraya taşınır.
- **Sink gidince:** PipeWire akışı kendiliğinden yedeğe taşır; rota silinmez, satır
  `output_available = false` gösterir.
- **Kullanıcı kazancı değiştirince:** satırın tüm akışlarına yazılır; |v−1| < 0.005 → kayıttan silinir
  ve akışlara 1.0 yazılır, sonra bir daha dokunulmaz.
- **Rota temizleme** (satır "Varsayılan"a döndü, gizlendi veya evrensel geçiş): akışın PipeWire hedef
  meta verisi silinir (`AudioBackend::clear_stream_target`, §7.2) ki akış artık varsayılanı izlesin.
- **Dış değişikliği benimseme (D6):** `applied[stream]` her yazmada ve ilk görüşte güncellenir. Bir
  akışın kazancı, Ubikit'in uyguladığından > 0.005 farklı gelirse (pavucontrol, GNOME Ayarlar,
  uygulamanın kendisi) ve satır gizli değil + kalıcıysa, değer kayda geçer (birlik → silinir) ve
  kardeş akışlara yayılır. Taşımalar benimsenmez ve zorla geri alınmaz (rota yalnızca yeni akışta ve
  cihaz dönüşünde uygulanır).

#### 5.1.3 Sessize alma ve sıfırlama

- `toggle_app_mute`: satır sessizse (kazanç ≤ 0.001 **veya** herhangi bir akışın PA sessiz bayrağı
  açık): PA sessiz bayrağı açık akışların bayrağı kapatılır; kazanç ≤ 0.001 ise
  `last_audible[key]` (yoksa 1.0) geri yazılır. Değilse `last_audible[key] = kazanç`, kazanç 0 yazılır
  (ve `app-volumes`'a 0 olarak kaydedilir — Vorssaint gibi kalıcı). `last_audible` bellekte tutulur.
- `reset_app_volume` = kazanç 1.0.

#### 5.1.4 Etkin olmayanları gizle

Kapalı → hepsi görünür. Açık → satır yalnızca **çalıyorsa** **veya** satır sesi birlik değilse **veya**
kayıtlı rotası varsa görünür. Özelleştirilmiş satır bu filtreyle asla gizlenmez; çalmaya başlayan satır
hemen görünür.

#### 5.1.5 Sabitleme ve özel sıralama (`MixerAppArrangement`'in birebir karşılığı)

- Depolama: `{"order": [anahtar…], "pinned": [anahtar…]}`; geçersiz JSON → boş; boş ve tekrar eden
  girdiler atılır.
- Sıralama: satırlar önce ada göre (Unicode küçük harfe çevrilmiş karşılaştırma), eşitlikte anahtara göre
  dizilir; ardından **kararlı** sıralama: sabitlenmişler önce; grup içinde `order`'daki sıraya göre;
  `order`'da olmayanlar sıralılardan sonra ve kendi alfabetik sıralarında.
- `pin(key)`: `pinned`'e ekler / çıkarır; `order`'a dokunmaz.
- `move(key, delta)`: aynı sabitleme grubundaki **görünen** satırlar arasında komşuyu bulur;
  `place(key, komşu, after = delta > 0)` çağırır. Komşu yoksa hiçbir şey olmaz.
- `place(key, target, after)`: ikisi de görünür ve aynı gruptaysa, grubun görünen anahtarları sırayla
  alınır, `key` çıkarılıp `target`'ın önüne/arkasına konur; sonra
  `order = unique(order + visible)` içinde **yalnızca bu grubun görünen anahtarlarının yuvaları** yeni
  sırayla doldurulur. Kapalı/gizli uygulamalar ve diğer grup yerlerini korur; sürükleme sabitleme
  durumunu değiştirmez; kaybolmuş satır kayıtlı düzeni ezemez.

#### 5.1.6 Gizli uygulamalar ve "Listedeki uygulamalar"

- `set_app_hidden(key, true)`: `hidden-apps[key] = görünen ad`; satırın canlı akışları kazanç 1.0'a ve
  varsayılan hedefe döndürülür (`clear_stream_target`), sonra **hiç dokunulmaz**. Kayıtlı kazanç ve rota
  silinmez. `false`: kayıttan çıkar; kayıtlı değerler yeniden uygulanır.
- Liste altbilgisi: "Listedeki uygulamalar" → hiçbir uygulama gizli değilse "Tümü", aksi hâlde
  "Gizli: N" (N = `hidden-apps` girdi sayısı). Açılınca her uygulama için onay kutusu (görünür = işaretli, gizli = işaretsiz),
  alfabetik; gizliler çalışmıyorken de listelenir; kalıcı olmayan satırlar listede yoktur.

#### 5.1.7 Kulaklık koruması (R§3)

- **Kulaklık mı?** (`sound::headphones::looks_like_headphones`): (1) etkin port türü `Headphones` veya
  `Headset` (libpulse `DevicePortType`, `pa_v14`); (2) düğümün veya kartın `device.form-factor` /
  `device.form_factor` özelliği `headphone` veya `headset`; (3) yedek ad sezgisi: açıklama + sink adı +
  etkin port açıklaması küçük harfe çevrilir, aksanlar sadeleştirilir, alfasayısal olmayanlar boşluk olur;
  şu alt dizgilerden biri geçerse evet: headphone(s), headset, earphone(s), earbud(s), airpod(s),
  earpod(s), galaxy buds, pixel buds, beats, bose qc, sony wh, sony wf, jabra, soundcore, kulaklık.
- **Kıs** (her anlık görüntü değişiminde önceki/yeni varsayılan çıkış karşılaştırılır), hepsi doğruysa:
  seçenek açık; önceki varsayılan kulaklıktı; önceki kimlikle hâlâ kulaklık olarak duran cihaz yok;
  yeni varsayılan var ve kulaklık değil; `last_lowered_for ≠ yeni varsayılan`.
  Eylem: yeni varsayılanın seviyesi `yüzde/100` yapılır; `last_lowered_for = yeni`. Önceki seviye yeni
  seviyeden **büyükse** geri yükleme noktası saklanır: `{device, port, saved, applied}` (bellekte).
- **Geri yükle:** bir kulaklık yeniden varsayılan olunca `last_lowered_for` sıfırlanır; geri yükleme
  noktası varsa ve hedef cihaz mevcut, etkin portu kayıtlı portla aynı ve seviyesi hâlâ
  |cur − applied| < 0.005 ise `saved` geri yazılır; nokta her durumda atılır. Özellik durunca da aynı
  deneme yapılır.
- Aynı sink'te port değişimi (dahili ses kartında jak çıkarma: "Kulaklık" → "Hoparlör"): kısma çalışır;
  kulaklık geri takılınca hedef port etkin olmadığından geri yükleme atlanır (kulaklığın seviyesini
  değiştirmemek için). Bilinen fark, §15.

#### 5.1.8 Tercih edilen mikrofon ve giriş seviyesi (R§4.3)

- `priority_active` = `audio_priority` kurulu ∧ `enabled` ∧ `input-enabled` (ayarlardan okunur).
- **Öncelik etkin değilken:** tercih yok (`''`) → sistem girişini izle. Tercih edilen cihaz bağlı ve şu
  anki varsayılan değil → varsayılan source yapılır (her cihaz listesi/varsayılan değişiminde yeniden).
  Bağlı ve zaten varsayılan → yazma yok. Bağlı değil → `preferred_unavailable = true`, seçici kayıtlı
  kimliği "Mikrofon kullanılamıyor" satırıyla gösterir, ileti "Bu mikrofon geri gelene kadar varsayılan
  kullanılıyor."; tercih silinmez.
- İlk geçersiz kılma özgün girişi bellekte saklar (`original`, `applied`). Özellik durunca (kapatma,
  kaldırma, servis kapanışı) özgün giriş, **yalnızca** geçerli giriş hâlâ `applied` ise ve özgün cihaz
  mevcutsa geri yüklenir.
- **Öncelik etkinken:** seçici geçerli girişi gösterir; seçmek doğrudan varsayılan source'u yazar ve geri
  yükleme kaydını iptal eder; `preferred-input` dokunulmadan kalır (öncelik kapanınca devreye girer).
- **Giriş seviyesi:** etkin giriş source'unun seviyesi, %0–100; kanallar oran korunarak ölçeklenir
  (en büyük kanal = hedef). `mic_mute` sessiz tutarken satır kilitlidir ve `set_input_volume`
  reddedilir. PA'da sessiz bayrağı seviyeden ayrı olduğundan seviye yazmak mikrofonu açamaz.

#### 5.1.9 Sistem çıkışı

- Seçici: tüm sink'ler (monitörler sink değildir), sıralama: varsayılan önce, sonra ada göre, sonra
  kimliğe göre. Geçerli olan "(geçerli)" ekiyle; varsayılan bilinmiyorsa "Çıkış kullanılamıyor".
- `set_output(id)`: varsayılan sink yazılır; **başarılıysa** `app-outputs = {}` ve rotalı tüm akışlar için
  `clear_stream_target`; kazançlar korunur. Başarısızsa rota/kazanç değişmez, `output.error =
  "Geçilemedi: {neden}"` (bir sonraki başarılı geçişte temizlenir).
- Sürgü: varsayılan sink seviyesi [0,1]; GNOME'un %100 üstü izni açıksa gösterim 1'de kırpılır.
  >0 yazılırken sink sessizse sessizlik de kaldırılır.

### 5.2 Çıkış değiştirici (R§2.3)

`sound::switcher::next_output(selected, available, current) -> Result<Option<Id>, NoneAvailable>`:

1. Adaylar = `selected` içinde temiz kimlikli ve şu an uygun (§5.3.1) olanlar, tekrarsız, **seçim
   sırasıyla**.
2. Aday yok → `Err(NoneAvailable)` → durum `error = "En az bir kullanılabilir çıkış seçin."`.
3. Şu anki çıkış (`optimistic` varsa o) adaylar arasındaysa → bir sonraki aday (sararak); bu, şu anki
   çıkışın kendisiyse (tek aday) → `Ok(None)` (başarı, geçiş yok, hata temizlenir).
4. Şu anki çıkış adaylar arasında değilse → ilk aday.

- Arka arkaya basışlar iyimser geçerliden döner: başarılı geçişten sonra `optimistic = hedef`; bir sonraki
  "varsayılanlar değişti" olayında temizlenir.
- Başarılı geçiş evrenseldir: `io.github.furkan.Ubikit.mixer/app-outputs` `{}` olarak yazılır (mixer
  kurulu olmasa da; mixer çalışıyorsa ayar değişikliğinde akış hedeflerini temizler, §6.3).
- `set_selected(id, on)`: saklanan liste görünen cihaz sırasına göre yeniden dizilir, mevcut olmayan seçili
  kimlikler sona eklenir (korunur). Boşalırsa `[]`.
- `set_shortcut_enabled(true)` ve seçim boşsa geçerli çıkış (uygunsa) seçilir.

### 5.3 Ses cihazı önceliği (R§5.3)

#### 5.3.1 Uygunluk ve katman

- Çıkış uygun = sink var **ve** (portu yok **veya** en az bir portu `available ≠ no`). Giriş uygun = monitör
  olmayan source için aynı koşul.
- Katman (`sound::priority::Tier`): kartı olmayan sink/source (null sink, filtre, loopback, combine) →
  **virtual**; kartın `device.form-factor` = `internal` **veya** (`device.bus` = `pci` ve etkin port türü
  HDMI/DisplayPort değil, ad `hdmi`/`iec958` içermiyor) → **builtin**; diğer her şey (USB, Bluetooth,
  HDMI) → **hardware**. Şu an bağlı olmayan liste girdileri **hardware** sayılır.

#### 5.3.2 Liste bakımı

- Boş liste (ilk anlık görüntüde) tohumlanır: geçerli cihaz, sonra builtin, hardware, virtual; katman
  içinde sunucunun sırası (dizin sırası).
- Listede olmayan yeni uygun cihaz `unplaced` kümesine girer; her yeni cihazda 2 s'lik yerleşim
  zamanlayıcısı yeniden kurulur. Süre dolunca hâlâ bağlı olan her `unplaced` (kimliğe göre sıralı)
  yerleştirilir: geçerliyse en başa; değilse ilk virtual girdinin önüne; kendisi virtual ise sona.
  Liste en çok 64 girdi (fazlası sondan atılır).
- `device-names`: listelerdeki her kimlik için son bilinen ad; listede olmayanlar budanır.
- Bağlı olmayan girdiler yerini korur ("Kullanılamıyor"), dönünce kendiliğinden öne geçebilir.

#### 5.3.3 Dayatma

- Tetik: uygun kimlik kümesinin değişmesi (bağlanma/ayrılma), liste düzenleme (`move`), bir yönün
  anahtarının açılması. **Yalnızca varsayılanın değişmesi tetik değildir** (elle seçim, cihaz değişene
  kadar kalır). İlk anlık görüntü ve her yeniden bağlanmadaki ilk görüntü taban çizgisidir.
- Olaylar 250 ms ile birleştirilir; ara durumlar yok sayılır, son yerleşik küme önceki yerleşik kümeyle
  karşılaştırılır.
- Hedef = listede şu an uygun olan ilk kimlik. Yoksa sisteme dokunulmaz. Hedef ≠ geçerli ise yazılır.
  Çıkış geçişi rotaları silmez; giriş geçişi tercih edilen mikrofonun geri yükleme kaydını geçersiz kılar
  (mixer bunu "geçerli ≠ applied" olarak görür).
- Yerleşmemiş bir cihaz geçerli varsayılansa o yön için dayatma atlanır.

### 5.4 Mikrofonu sessize al (R§4.2)

#### 5.4.1 Sessize alma

- Tüm source'lar (monitörler hariç; sanal kaynaklar dahil) için: zaten sessizse **sahiplenilmez**; değilse
  `set_source_mute(true)`; başarılıysa kimlik `claimed`'e eklenir.
- Başarısız yazma, source `RUNNING` durumdaysa (bir uygulama kayıt yapıyorsa) sonucu **kısmi** yapar;
  boşta source'un hatası kısmi saymaz.
- `muted = true` ve sahiplenme listesi durum dosyasına atomik yazılır (§6.4).

#### 5.4.2 Sesi açma

- Yalnızca **şu an mevcut** sahiplenilmiş source'ların sessizliği kaldırılır ve listeden çıkar. Mevcut
  olmayan sahiplenilmişler `pending_release`'te kalır; o cihaz geri geldiğinde (sessiz değilken)
  sessizliği kaldırılır ve listeden çıkar.
- Sahiplenme kaydı **yok** (`null`: hiç izlenmemiş, ör. elle düzenlenmiş dosya) → mevcut tüm source'lar
  açılır; **boş liste** → hiçbiri.
- Bir source açılamazsa sonuç kısmidir ("Bazı mikrofonlar hâlâ sessizde").

#### 5.4.3 Yeniden dayatma

- `muted` iken: yeni source eklenirse veya varsayılan source değişirse sessize alma yeniden çalıştırılır
  (yeni gelen hemen sessize alınır ve sahiplenilir).
- **Linux eki (D13):** sahiplenilmiş bir source'un sessizliği Ubikit dışında kaldırılırsa (ör. GNOME'un
  `XF86AudioMicMute` tuşu, GNOME Ayarlar), bu kullanıcı kararı sayılır: o sahiplenme düşer; düşen
  **varsayılan source** ise tam "sesi aç" akışı çalışır ve `muted = false` olur. Böylece gösterge yalan
  söylemez ve Ubikit kullanıcıyla kavga etmez.

#### 5.4.4 Yaşam döngüsü

- `start()`: durum dosyasında `muted = true` ise sessize alma çalıştırılır (sahiplenilmişler zaten
  sessizse yazılmaz).
- `stop()` (özellik kapatıldı/kaldırıldı): sesi açma çalıştırılır, `muted = false` kaydedilir.
- `shutdown()` (servis kapanışı, §7.1): sahiplenilmiş source'lar açılır **ama** dosyada `muted = true`
  ve sahiplenme listesi korunur; bir sonraki başlangıçta yeniden sessize alınır (Vorssaint: "çıkışta
  aç, yeniden açılışta sessiz kal").
- Servis çökerse mikrofonlar sessiz kalır; yeniden başlayınca durum dosyasından devam edilir.
- `mixer` giriş seviyesi kilidini `AudioHub::mic_muted` bayrağından okur (§7.2.4).

## 6. GSettings ve durum dosyası

### 6.1 Kök şema eki

| Anahtar | Tip | Varsayılan | Yazan |
|---|---|---|---|
| `preset-offered` | `as` | `[]` | ubikitd (`ApplyPreset`), ubikit-settings (öneri bandı) |

### 6.2 Özellik şemaları

Her şema `io.github.furkan.Ubikit.<id-kebab>`, yol `/io/github/furkan/Ubikit/features/<id-kebab>/`.

**`io.github.furkan.Ubikit.mixer`**

| Anahtar | Tip | Varsayılan | Aralık / biçim |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `app-volumes` | `s` | `'{}'` | JSON nesne `{anahtar: sayı}`; değer [0,2]'ye kırpılır, sonlu değil → silinir, birlik silinir |
| `app-outputs` | `s` | `'{}'` | JSON nesne `{anahtar: sink-adı}` |
| `hide-inactive-apps` | `b` | `false` | — |
| `hidden-apps` | `s` | `'{}'` | JSON nesne `{anahtar: görünen-ad}` |
| `arrangement` | `s` | `'{}'` | JSON nesne `{"order": [..], "pinned": [..]}`; eksik alan = boş |
| `lower-volume-on-headphones-disconnect` | `b` | `false` | — |
| `headphones-disconnect-volume-percent` | `u` | `25` | `<range min="10" max="100"/>` |
| `preferred-input` | `s` | `''` | source adı; `''` = Varsayılan |

**`io.github.furkan.Ubikit.sound-output-switcher`**

| Anahtar | Tip | Varsayılan | Not |
|---|---|---|---|
| `enabled` | `b` | `true` | Ubikit'in genel özellik anahtarı |
| `shortcut-enabled` | `b` | `false` | "Kısayolla çıkış değiştir" |
| `ubikit-output-switcher-shortcut` | `as` | `['<Control><Alt><Super>s']` | Mutter tuş bağlama anahtarı |
| `devices` | `as` | `[]` | Döngüdeki sink adları, sıralı |

**`io.github.furkan.Ubikit.audio-priority`**

| Anahtar | Tip | Varsayılan | Not |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `output-enabled` | `b` | `true` | — |
| `input-enabled` | `b` | `true` | — |
| `output-devices` | `as` | `[]` | en çok 64 |
| `input-devices` | `as` | `[]` | en çok 64 |
| `device-names` | `s` | `'{}'` | JSON nesne `{kimlik: ad}` |

**`io.github.furkan.Ubikit.mic-mute`**

| Anahtar | Tip | Varsayılan | Not |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `shortcut-enabled` | `b` | `false` | "Genel kısayol" |
| `ubikit-mic-mute-shortcut` | `as` | `['<Control><Alt><Super>m']` | Mutter tuş bağlama anahtarı |
| `show-indicator` | `b` | `true` | "Sessizdeyken üst barda göster" |

Kısayol anahtar adları `ubikit-` önekiyle **küresel olarak benzersizdir**: Mutter tuş bağlama adları
şemadan bağımsız tek bir ad uzayındadır.

### 6.3 Doğrulama, yazma ve yankı kuralı

- Çekirdeğin `KeyType` kümesi değişmez (`b`, `u`, `s`, `as`). Yapılı veriler `s` içinde JSON'dur (D3);
  sade sıralı kimlik listeleri `as`'tır (D4).
- `ubikit-core::sound::prefs` her JSON anahtarı için `parse_*`/`to_json` sağlar: geçersiz JSON → boş
  değer + `warn` günlüğü (anahtar yeniden yazılmaz, bir sonraki kullanıcı değişikliğinde düzelir);
  kimlikler kırpılır, boş/512+ karakter/kontrol karakterli olanlar atılır; nesne başına en çok 1024 girdi
  (anahtar sırasına göre ilk 1024).
- **İçe aktarma:** `transfer::plan_import`, `s` tipli JSON anahtarlarının içeriğini de denetler
  (`settings::json_shape(schema, key) -> Option<JsonShape::Object>`): ayrıştırılamayan veya üst düzeyi
  nesne olmayan değer tüm içe aktarmayı reddeder — yeni `ImportError::InvalidValue(name)`,
  "{}: geçersiz değer". (Vorssaint "yanlış saklama tipindeki düzeni reddet" testinin karşılığı.)
  Dışa aktarma biçimi değişmez.
- **Özellikler ayar yazabilir (çekirdek değişikliği):** `FeatureCtx`'e
  `writes: &RefCell<Vec<SettingWrite>>` ve `ctx.set(schema, key, value)` eklenir. Yazmalar sahnelenir,
  çalışma zamanı çağrı (`start`/`invoke`/`settings_changed`) bitince sırayla uygular; hata `warn` ile
  günlüğe yazılır. Okumalar çağrı boyunca eski değeri görür (özellik zaten kendi bellek içi doğrusunu tutar).
- **Yankı kuralı:** her ses özelliği yazdığı/okuduğu her JSON/`as` anahtarının son ham değerini
  (`last_seen`) tutar. `settings_changed`'de saklanan ham değer `last_seen`'e eşitse hiçbir şey yapılmaz
  (kendi yankısı veya ilgisiz anahtar); farklıysa **dış değişiklik** sayılır: benimsenir, bekleyen gecikmeli
  yazma iptal edilir ve etkiler uygulanır (ör. `app-outputs` boşaldıysa hedefler temizlenir).
- `app-volumes` sürgü sürüklenirken 500 ms gecikmeli (trailing) yazılır; diğer tüm anahtarlar hemen.

### 6.4 Durum dosyası (yalnızca `mic_mute`)

`${XDG_STATE_HOME:-~/.local/state}/ubikit/mic-mute.json`:

```json
{ "version": 1, "muted": true, "claimed": ["alsa_input.usb-…", "…"] }
```

`claimed: null` = sahiplenme kaydı yok (§5.4.2). Geçici dosya + `rename` ile atomik yazılır; okunamazsa
`{muted: false, claimed: []}` kabul edilir ve `warn` günlüğü yazılır. Ayarlar dışa aktarımına girmez (D7).
Yol `ubikit-core::paths::state_dir()` ile hesaplanır.

## 7. Mimari

### 7.1 Çekirdek (ubikit-core) değişiklikleri

```
crates/ubikit-core/src/
  feature.rs     FeatureCtx { settings, writes }, ctx.set(); Feature::shutdown() (varsayılan: stop())
  runtime.rs     sahnelenen yazmaları uygular; stop_all() → shutdown(); backend_mut() (pub);
                 RuntimeError::{UnknownAction, UnknownPreset}; apply_preset → preset-offered
  settings.rs    yeni anahtar sabitleri, schema_defaults(), u32_range (headphones %),
                 json_shape()
  transfer.rs    ImportError::InvalidValue
  paths.rs       state_dir()
  presets.rs     essential += sound_output_switcher, mic_mute
  sound/
    mod.rs        ortak tipler: DeviceId, AppKey, Direction, Tier
    prefs.rs      JSON/as anahtarlarının ayrıştırma + temizleme + serileştirmesi
    percent.rs    parse_percent(text, max) (R§1.1 kuralları), birlik/kırpma yardımcıları
    apps.rs       is_listable, app_key, display_name, satır gruplama, hide-inactive filtresi
    arrangement.rs Arrangement (order/pinned, ordered, pin, move, place)
    switcher.rs   next_output, reorder_selection
    priority.rs   tier sınıflandırma girdileri, seed, place_new, availability_changed, target
    headphones.rs looks_like_headphones, HeadphoneGuard durum makinesi
    mic.rs        MuteState, plan_mute, plan_unmute, on_device_event (claim/pending/harici açma)
    input.rs      resolve_input, restorable_input
```

`sound/*` saf fonksiyonlardır; girdileri küçük düz yapılardır (`DeviceView`, `StreamView`), libpulse
türlerine bağlı değildir. Ayarlar uygulaması da `prefs`, `percent` ve `arrangement`'ı kullanır.

### 7.2 Servis (ubikitd) modülleri

```
crates/ubikitd/src/
  audio/
    mod.rs       AudioBackend trait'i, Snapshot/Device/Stream tipleri, Change, AudioError
    pulse.rs     PulseBackend: libpulse-binding + libpulse-glib-binding (GLib ana döngüsünde)
    fake.rs      FakeBackend: bellek içi sunucu, çağrı günlüğü, hata enjeksiyonu
    hub.rs       AudioHub: paylaşılan bağlantı, referans sayımı, olay birleştirme, mic_muted bayrağı
    testing.rs   io.github.furkan.Ubikit1.Testing D-Bus nesnesi (yalnızca sahte arka uçta)
  features/
    timer.rs     GlibScheduler (genelleştirilmiş: eylem adı + belirteç)
    mixer.rs  output_switcher.rs  audio_priority.rs  mic_mute.rs
    state_file.rs  (mic_mute için atomik JSON)
```

Bağımlılıklar (workspace): `libpulse-binding = { version = "2.30", default-features = false,
features = ["pa_v14"] }` (port türü ve kullanılabilirlik grubu için), `libpulse-glib-binding = "2.29"`.
Derleme bağımlılığı `libpulse-dev` (kurulu). `libpipewire-0.3-dev` **gerekmez** (Aşama 0 spec'indeki not
güncellenir). Çalışma zamanı: `libpulse0` (`$auto`), `pipewire-bin` (`pw-metadata`, §7.2.2).

#### 7.2.1 `AudioBackend` trait'i

```rust
pub type StreamId = u32;           // sink-input dizini (= PipeWire global id)
pub type DeviceId = String;        // sink/source adı (kararlı UID)

pub enum Direction { Output, Input }          // ubikit-core::sound'dan yeniden dışa aktarılır

pub struct Port {
    pub name: String,
    pub description: String,
    pub port_type: PortType,       // libpulse DevicePortType'ın aynası: Headphones, Headset, Speaker, Hdmi, …
    pub available: Availability,   // Yes | No | Unknown
}

// Arka uç yalnızca ham alanları doldurur; katman (§5.3.1) ve kulaklık (§5.1.7) kararlarını
// ubikit-core::sound bu alanlardan hesaplar.
pub struct Device {
    pub id: DeviceId,
    pub description: String,
    pub props: BTreeMap<String, String>,              // sink/source proplist
    pub card_props: Option<BTreeMap<String, String>>, // None = kartı yok (null sink, filtre…)
    pub active_port: Option<Port>,  // { name, description, port_type, available }
    pub ports: Vec<Port>,           // uygunluk: boş veya en az biri available ≠ No
    pub level: f64,                 // en büyük kanal / PA_VOLUME_NORM (kübik ölçek)
    pub muted: bool,
    pub running: bool,              // RUNNING durumunda mı (source: kayıt yapılıyor)
}

pub struct Stream {
    pub id: StreamId,
    pub props: BTreeMap<String, String>,   // application.*, media.*, event.id …
    pub sink: Option<DeviceId>,
    pub gain: f64,                 // en büyük kanal, doğrusal genlik (pa_sw_volume_to_linear)
    pub muted: bool,
    pub corked: bool,
}

pub struct Snapshot {
    pub sinks: Vec<Device>, pub sources: Vec<Device>, // monitör source'lar dahil edilmez
    pub streams: Vec<Stream>,
    pub default_sink: Option<DeviceId>, pub default_source: Option<DeviceId>,
}

pub struct Change { pub streams: bool, pub sinks: bool, pub sources: bool,
                    pub defaults: bool, pub connection: bool }

pub enum Connection { Connected, Reconnecting }

#[derive(thiserror::Error)]
pub enum AudioError { NotConnected, Timeout, NoSuchEntity(String), Rejected(String), Io(String) }

#[async_trait(?Send)]
pub trait AudioBackend {
    async fn connect(&self) -> Result<(), AudioError>;      // ilk tam eşitlemeyi bekler
    fn disconnect(&self);
    fn connection(&self) -> Connection;
    fn snapshot(&self) -> Snapshot;                         // önbellekten kopya
    fn set_listener(&self, on_change: Box<dyn Fn(Change)>);
    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError>;
    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError>;
    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError>;
    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError>;
    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError>;
    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError>;
    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError>;
}
```

Her işlem 3 s zaman aşımıyla sarılır (`AudioError::Timeout`). Kazanç/seviye yazmaları kanal dengesini
korur: tüm kanallar `hedef / en büyük kanal` oranıyla ölçeklenir; tüm kanallar 0 ise hepsi hedefe eşitlenir.
Sonlu olmayan değer arka uca hiç ulaşmaz (çekirdek kırpar).

#### 7.2.2 `PulseBackend`

- `libpulse_glib_binding::Mainloop::new(Some(&glib::MainContext::default()))`; bağlam adı "Ubikit",
  proplist `application.id = io.github.furkan.Ubikit`, `application.name = Ubikit`,
  bayrak `NOAUTOSPAWN` (pipewire-pulse soket etkinleştirmelidir).
- Bağlanınca: `get_server_info`, `get_card_info_list`, `get_sink_info_list`, `get_source_info_list`,
  `get_sink_input_info_list` → önbellek; sonra `subscribe(SINK|SOURCE|SINK_INPUT|SERVER|CARD)`. Olay
  geldikçe ilgili nesne dizinle yeniden okunur (veya silinir) ve dinleyiciye `Change` bildirilir.
  Kart özellikleri kart dizinine göre önbelleklenir; sink/source'un `card_props` alanı buradan doldurulur.
- Monitör source'ları (`monitor_of_sink` geçerli) önbelleğe alınmaz.
- Geri çağrılar `'static`'tir ve iç duruma `Weak<RefCell<Inner>>` ile erişir; işlem tamamlanmaları
  `futures_channel::oneshot` ile `async` yöntemlere döner.
- **`clear_stream_target(id)`:** PulseAudio protokolü hedef meta verisini silemez; WirePlumber 0.4'te
  taşınan akış `target.object`/`target.node` meta verisiyle **sabitlenir** ve varsayılan değişince
  izlemez. Bu yüzden tek istisna olarak `pw-metadata -n default -d <id> target.object` ve
  `… target.node` alt süreçleri çalıştırılır (`gio::Subprocess`, ana döngüyü bloklamadan). Başarısızsa
  (ikili yok / sıfır dışı çıkış) yedek: akış o anki varsayılan sink'e taşınır + `warn` (D2).
  Planın ilk görevi bu davranışı bu makinede doğrular (§14 kabul 9).
- Bağlam `Failed`/`Terminated` olursa: bekleyen işlemler `NotConnected` ile düşer, `connection =
  Reconnecting`, dinleyiciye `Change { connection: true }`; 1, 2, 4, 8, 16, 30, 30… s aralıklarla yeniden
  bağlanma. Yeniden bağlanınca tam eşitleme ve `Change` (tümü true + connection).
- Kazanç dönüşümü: `Volume::from(VolumeLinear(g))` (= `pa_sw_volume_from_linear`); seviye dönüşümü:
  `level * PA_VOLUME_NORM` (GNOME'un yaptığı gibi doğrudan).

#### 7.2.3 `FakeBackend`

Bellek içi `Snapshot`; her yazma anlık görüntüyü değiştirir, çağrı günlüğüne
(`Vec<Call>`: `{op, id, value}`) eklenir ve gerçek sunucu gibi bir `Change` yankısı üretir. Test API'si:
`add_sink/remove_sink/add_source/remove_source/add_stream/remove_stream/set_default_external/
set_gain_external/set_mute_external/set_corked/disconnect/reconnect/fail_next(op, n)/take_calls()`.
Sahte arka uç her akış için iç bir `pinned` bayrağı tutar: `move_stream` onu açar,
`clear_stream_target` kapatır; dış `set_default` sabitlenmemiş akışları yeni varsayılana taşır
(WirePlumber'ın "varsayılanı izle" davranışının modeli).

#### 7.2.4 `AudioHub`

- `Rc<AudioHub>` tek örnektir; `features::all()` onu dört ses özelliğine paylaştırır.
- Arka uç seçimi: `UBIKIT_AUDIO_BACKEND=fake` → `FakeBackend` (+ isteğe bağlı
  `UBIKIT_AUDIO_FAKE_FIXTURE=<json>` başlangıç durumu) ve `testing.rs` D-Bus nesnesi kaydedilir;
  aksi → `PulseBackend`. (Aynı kullanıcı oturumunda ortam değişkeni güvenlik sınırı değildir.)
- `acquire(feature_id) -> Result<(), AudioError>`: ilk edinimde `connect()` (en çok 5 s); abone listesine
  ekler. `release(feature_id)`: son bırakışta `disconnect()`. Böylece hiçbir ses özelliği çalışmıyorken
  ses sunucusuna bağlantı yoktur.
- **Olay birleştirme:** arka uç `Change` bildirince hub bayrakları OR'lar ve 50 ms'lik tek bir GLib
  zamanlayıcısı kurar; süre dolunca her abone için
  `Msg::Internal { feature, action: "_audio", args: {"streams":…, "sinks":…, "sources":…,
  "defaults":…, "connection":…} }` gönderir.
- `set_mic_muted(bool)`: `mic_mute` çağırır; değer değişirse aynı yoldan `{"policy": true}` gönderilir
  (mixer giriş kilidini günceller).

### 7.3 Olay akışı ve iş parçacıkları

Her şey servisin ana (GLib) iş parçacığında çalışır; Aşama 0 kuralı korunur (tokio yok).

```
pipewire-pulse ──(libpulse, GLib kaynakları)──► PulseBackend önbelleği ──Change──► AudioHub
   ▲                                                                              │ 50 ms birleştir
   │ async işlemler (oneshot)                                                     ▼
Feature::invoke ◄── Runtime ◄── async_channel ◄── Msg::Internal{feature,"_audio"} ┘
   │                    ▲
   │                    └── Msg::Call (zbus iş parçacığı: Invoke/GetState…)
   └── state() farkı ──► FeatureStateChanged sinyali (Aşama 0 mekanizması)
```

- `Msg::Internal` ile gelen `_` önekli eylemler (`_audio`, `_persist`, `_enforce`, `_place`) **iç**
  eylemlerdir; `api.rs` dışarıdan `_` ile başlayan eylemi `InvalidArgs` ("Bilinmeyen eylem: {}") ile
  reddeder. Keep Awake'in `expire` eylemi uyumluluk için olduğu gibi kalır.
- Zamanlayıcılar `features/timer.rs::GlibScheduler::schedule(after, action, token)` ile kurulur; eski
  belirteçli çağrılar yok sayılır (Keep Awake deseni). Keep Awake `"expire"` adını geçirir.
- Runtime bir `invoke` beklerken (`await`) libpulse geri çağrıları aynı ana bağlamda işlenmeye devam eder;
  geri çağrılar runtime'a dokunmadığı için kilitlenme olmaz. Arka uç dinleyicisi yalnızca
  `try_send` yapar.
- Durum sinyali hacmi: hub 50 ms birleştirdiği ve eklenti sürgü yazmalarını 50 ms'de bire indirdiği için
  özellik başına en çok ~20 sinyal/s; mixer durumu birkaç KB'dir.

### 7.4 Özelliklerin iç durumu

| Özellik | Bellekte | Ayarda | Dosyada |
|---|---|---|---|
| `mixer` | `volumes`, `routes`, `hidden`, `arrangement`, `applied[stream]`, `touched`, `seen_streams`, `last_audible`, `HeadphoneGuard`, `prev_output_view`, giriş `original/applied`, `output_error`, `input_error`, `last_seen` | §6.2 | — |
| `sound_output_switcher` | `optimistic`, `error`, `shortcut_error`, `last_seen` | §6.2 | — |
| `audio_priority` | `settled_outputs/inputs`, `pending_*`, `unplaced_*`, `last_seen` | §6.2 | — |
| `mic_mute` | `MuteState { muted, claimed, pending_release, expected_mute }`, `shortcut_error`, `last_outcome` | §6.2 | §6.4 |

Ses özellikleri `start()`'ta `hub.acquire`, `stop()`/`shutdown()`'da `hub.release` çağırır. `start()`
bağlanamazsa `Err("Ses sunucusuna bağlanılamadı: {}")` → özellik `error` durumuna geçer (Aşama 0 deseni,
"Tekrar dene"). Çalışırken bağlantı koparsa özellik `running` kalır, durumda `server: "reconnecting"`
görünür, eylemler `Failed("Ses sunucusuna bağlı değil")` döner; bağlantı dönünce durum kendiliğinden düzelir.

`mixer.stop()` (özellik kapatıldı/kaldırıldı): kulaklık geri yükleme denemesi, giriş geri yükleme,
`touched` akışlara kazanç 1.0 + `clear_stream_target` (Vorssaint'te tap kalkınca uygulamalar dokunulmamış
çalar; WirePlumber'ın akış belleği de böylece %100'e döner). Kayıtlı ayarlar silinmez.
`mixer.shutdown()` (servis kapanışı/yeniden başlatma): kulaklık ve giriş geri yüklemesi aynı, ancak
akış kazançları ve hedefleri **olduğu gibi bırakılır** (D24).

### 7.5 Ölçekler (D1)

- **Uygulama satırı** = Vorssaint'teki gibi doğrusal genlik kazancı: %50 = −6 dB, %200 = +6 dB.
  PA akış ses düzeyine `pa_sw_volume_from_linear` ile çevrilir. (pavucontrol/`wpctl` aynı akışı kübik
  ölçekte gösterir: %50 → 0.79, %150 → 1.14, %200 → 1.26.)
- **Sistem çıkışı / mikrofon / kulaklık koruması yüzdesi** = GNOME'un ses sürgüsüyle aynı kübik ölçek
  (`seviye = en büyük kanal / PA_VOLUME_NORM`); Ubikit'in %40'ı GNOME hızlı ayarlarının %40'ıdır.

## 8. D-Bus eylemleri ve durum JSON'u

API sürümü **1** kalır (yalnızca eklemeler). Her eylem, Aşama 0'daki gibi özelliğin güncel durumunu
döndürür; aşağıda ayrıca belirtilen `outcome` alanı yalnızca o dönüşte vardır, sinyallerde yoktur.
Ortak alanlar: `status`, `message?` (Aşama 0) ve ses özelliklerinde `server: "connected" | "reconnecting"`.
Kimlikler (`id`) PA sink/source adlarıdır. Eksik/yanlış tipli argüman → `InvalidArgs`
("Eksik veya geçersiz argüman: {}"); sayılar aralığa **kırpılır** (reddedilmez).

### 8.1 `mixer`

**Durum:**

```json
{
  "status": "running",
  "server": "connected",
  "output": {
    "devices": [ {"id": "alsa_output.pci-0000_00_1f.3.analog-stereo",
                  "name": "Built-in Audio Analog Stereo", "current": true, "headphones": false} ],
    "current": "alsa_output.pci-0000_00_1f.3.analog-stereo",
    "volume": 0.58,
    "muted": false,
    "error": null
  },
  "input": {
    "devices": [ {"id": "alsa_input.pci-0000_00_1f.3.analog-stereo",
                  "name": "Built-in Audio Analog Stereo", "current": true} ],
    "selected": "",
    "preferred_unavailable": false,
    "priority_active": false,
    "volume": 0.17,
    "muted": true,
    "locked": false,
    "error": null
  },
  "apps": [ {
    "key": "firefox", "persistent": true, "name": "Firefox", "icon": "firefox",
    "volume": 1.0, "muted": false, "playing": true, "pinned": false,
    "output": "", "output_available": true, "streams": 2
  } ],
  "app_list": [ {"key": "firefox", "name": "Firefox", "hidden": false},
                {"key": "spotify", "name": "Spotify", "hidden": true} ],
  "options": {
    "hide_inactive_apps": false,
    "lower_volume_on_headphones_disconnect": false,
    "headphones_disconnect_volume_percent": 25
  }
}
```

- `output.current`/`volume`: varsayılan sink yoksa `null` (seçici "Çıkış kullanılamıyor").
- `input.selected`: seçicinin değeri — öncelik etkin değilken `preferred-input` (`""` = Varsayılan),
  etkinken geçerli source. `input.volume`/`muted`: etkin source; yoksa `null`/`false`.
  `locked`: `mic_mute` sessiz tutuyor.
- `apps`: görünür satırlar, son sırasıyla (gizliler ve "etkin olmayanları gizle" filtresi uygulanmış).
  `volume` 0–2; `muted` §5.1.3; `output` kayıtlı rota (`""` = Varsayılan); `output_available = false`
  kayıtlı rota cihazı yokken.
- `app_list`: "Listedeki uygulamalar" için şu an var olan kalıcı uygulamalar + tüm gizliler, alfabetik.

**Eylemler:**

| Eylem | Argümanlar | Etki / hata |
|---|---|---|
| `set_output` | `{"id": s}` | §5.1.9. Bilinmeyen id → `InvalidArgs`. Sunucu reddi → `Ok`, `output.error` dolu |
| `set_output_volume` | `{"volume": n}` [0,1] | Varsayılan sink seviyesi; >0 ise sessizlik kalkar |
| `set_input` | `{"id": s}` (`""` = Varsayılan) | §5.1.8. Sunucu reddi → `Ok`, `input.error` dolu |
| `set_input_volume` | `{"volume": n}` [0,1] | `locked` iken `Failed("Mikrofon sessizdeyken seviye değiştirilemez")` |
| `set_app_volume` | `{"key": s, "volume": n}` [0,2] | §5.1.2; kalıcı değilse kaydedilmez |
| `toggle_app_mute` | `{"key": s}` | §5.1.3 |
| `reset_app_volume` | `{"key": s}` | kazanç 1.0 |
| `set_app_output` | `{"key": s, "id": s}` (`""` = Varsayılan) | Rota yaz + akışları taşı / hedefi temizle. id mevcut olmalı ya da satırın kayıtlı rotasıyla aynı olmalı |
| `set_app_pinned` | `{"key": s, "pinned": b}` | Kalıcı olmayan → `InvalidArgs` |
| `move_app` | `{"key": s, "delta": -1 \| 1}` | §5.1.5 `move` |
| `place_app` | `{"key": s, "target": s, "after": b}` | §5.1.5 `place` (ayarlar uygulaması sürükle-bırak) |
| `set_app_hidden` | `{"key": s, "hidden": b}` | §5.1.6; ad, satırdan veya `hidden-apps`'ten alınır |
| `set_option` | `{"name": s, "value": …}` | `hide_inactive_apps` (b), `lower_volume_on_headphones_disconnect` (b), `headphones_disconnect_volume_percent` (u, [10,100]'e kırpılır, 5'in katına yuvarlanır) |
| `retry` | — | Aşama 0 |

Bilinmeyen `key` (satır yok ve gizli değil) → `InvalidArgs("Bu uygulama artık listede değil")`.

### 8.2 `sound_output_switcher`

**Durum:**

```json
{
  "status": "running", "server": "connected",
  "shortcut_enabled": false,
  "shortcut": ["<Control><Alt><Super>s"],
  "shortcut_error": null,
  "devices": [ {"id": "alsa_output…", "name": "Built-in Audio Analog Stereo",
                "current": true, "selected": true, "headphones": false} ],
  "error": null
}
```

`devices`: şu an uygun çıkışlar, mixer çıkış sırasıyla (seçili olup bağlı olmayanlar görünmez ama
saklanır). `error`: son döngü başarısızsa "En az bir kullanılabilir çıkış seçin.", sonraki başarıda `null`.

| Eylem | Argümanlar | Etki |
|---|---|---|
| `cycle` | — | §5.2. `outcome`: `{"switched": b, "device": {"id","name","headphones"} \| null, "failed": b}` |
| `set_shortcut_enabled` | `{"enabled": b}` | Boş seçimde geçerli çıkışı seçer |
| `set_selected` | `{"id": s, "selected": b}` | §5.2 sıralama kuralı |
| `shortcut_status` | `{"ok": b}` | Eklenti tuş bağlama sonucunu bildirir → `shortcut_error` |

`cycle`, `shortcut-enabled = false` iken de çalışır (panel düğmesi yoktur; kısayol kapalıyken eklenti
bağlamayı kaldırır). Sunucu reddi → `outcome.failed = true`, `error = "Geçilemedi: {neden}"`.

### 8.3 `audio_priority`

**Durum:**

```json
{
  "status": "running", "server": "connected",
  "output": { "enabled": true,
              "devices": [ {"id": "…", "name": "…", "rank": 1, "available": true, "current": true} ] },
  "input":  { "enabled": true, "devices": [ … ] }
}
```

`devices`: listenin tamamı, sırayla; bağlı olmayanlarda `name` = `device-names`'teki son bilinen ad
(yoksa kimlik), `available = false`.

| Eylem | Argümanlar | Etki |
|---|---|---|
| `set_enabled` | `{"kind": "output" \| "input", "enabled": b}` | Açılınca dayatma tetiklenir |
| `move` | `{"kind": …, "id": s, "index": u}` | Girdiyi listede `index`'e taşır (kırpılır); dayatma tetiklenir. Panel "Yukarı/Aşağı taşı" `index ± 1` gönderir |

### 8.4 `mic_mute`

**Durum:**

```json
{
  "status": "running", "server": "connected",
  "muted": false,
  "show_indicator": true,
  "shortcut_enabled": false,
  "shortcut": ["<Control><Alt><Super>m"],
  "shortcut_error": null
}
```

| Eylem | Argümanlar | Etki |
|---|---|---|
| `toggle` | — | Sessizse aç, değilse sessize al. `outcome`: `"muted" \| "unmuted" \| "partial_mute" \| "partial_unmute"` |
| `mute` / `unmute` | — | Aynı `outcome` |
| `set_option` | `{"name": "show_indicator" \| "shortcut_enabled", "value": b}` | Ayarı yazar |
| `shortcut_status` | `{"ok": b}` | → `shortcut_error` |

Durmuş özellik için Aşama 0 kuralı geçerlidir (`NotRunning`).

### 8.5 Test nesnesi (yalnızca `UBIKIT_AUDIO_BACKEND=fake`)

Nesne `/io/github/furkan/Ubikit/Testing`, arayüz `io.github.furkan.Ubikit1.Testing`:

```
Apply(s ops_json) → s     ops: [{"op":"add_sink","device":{…}}, {"op":"remove_sink","id":…},
                                {"op":"add_source",…}, {"op":"remove_source",…},
                                {"op":"add_stream","stream":{…}}, {"op":"remove_stream","id":…},
                                {"op":"set_default","dir":"output","id":…},
                                {"op":"set_gain","id":…,"gain":…}, {"op":"set_mute",…},
                                {"op":"set_corked",…}, {"op":"disconnect"}, {"op":"reconnect"},
                                {"op":"fail","method":"set_default","times":1}]
                          → dönüş: güncel anlık görüntü JSON'u
Calls() → s               arka uca yapılan yazmalar (okununca boşaltılır)
```

Gerçek arka uçta bu nesne **hiç kaydedilmez**.

## 9. GNOME Shell eklentisi

### 9.1 Dosyalar

```
extension/ubikit@furkan.github.io/
  panel/indicator.js     sekmeler; mixer sekmesi MixerView'a; mic rozeti; loading
  panel/model.js         + loading; mic_mute Kontroller satırı modeli
  panel/mixer.js         MixerView (artımlı güncelleme)
  panel/mixer-model.js   saf: durumlar → görünüm modeli (gjs testli)
  panel/sound-widgets.js Collapsible, InlinePicker, PercentLabel, VolumeRow, AppRow
  panel/priority.js      öncelik bölümü (Seçenekler içinde veya bağımsız)
  panel/switcher.js      çıkış değiştirici bölümü (Seçenekler içinde veya bağımsız)
  shortcuts.js           tuş bağlamaları + OSD
  icons/ubikit-boost-symbolic.svg   özgün şimşek simgesi
  stylesheet.css         .ubikit-mixer, .ubikit-boost, .ubikit-mic-muted, .ubikit-playing-dot …
```

`dbus/client.js`: `invoke()` ayrıştırılmış dönüşü verir; aynı hata metni 5 s içinde tekrar bildirilmez
(sürgü sürüklerken bildirim yağmuru olmasın); `GetState` eklenir.

### 9.2 Mixer sekmesi yerleşimi

Sekme içeriği: `mixer` kuruluysa **Mixer bölümü** (aşağıda; Seçenekler'inde değiştirici ve öncelik
gömülüdür). `mixer` kurulu değilse, kurulu olan `sound_output_switcher` ve/veya `audio_priority`
bölümleri bağımsız gösterilir. Menü genişliği `.ubikit-mixer { min-width: 24em; }`.

Mixer bölümü (yukarıdan aşağı, Vorssaint `MixerSection` sırası):

1. **Çıkış bloğu**
   - Satır: `audio-speakers-symbolic` + "Çıkış" (ikincil renk) · sağda seçici düğmesi (geçerli ad,
     ortadan kısaltılmış, en çok ~13em, `pan-down-symbolic`). Tıklayınca altında satır içi liste açılır:
     her çıkış `PopupMenuItem`, geçerlide `Ornament.CHECK` ve " (geçerli)". Cihaz yoksa "Çıkış
     bulunamadı"; geçerli bilinmiyorsa düğme "Çıkış kullanılamıyor".
   - Ses satırı: simge (`audio-volume-high-symbolic`, sessiz veya ≤%0.1 ise
     `audio-volume-muted-symbolic`; tıklanmaz — Vorssaint'te de durağan), `Slider` (0–1), yüzde etiketi
     (2.6em, tıklanınca düzenlenir, en çok 100).
   - Hata satırı: `dialog-warning-symbolic` + `output.error`.
2. **Mikrofon bloğu** — "Mikrofon" + seçici: ilk satır "Varsayılan", sonra girişler; tercih bağlı değilse
   ek satır "Mikrofon kullanılamıyor" (işaretli) ve altında ileti "Bu mikrofon geri gelene kadar
   varsayılan kullanılıyor."; giriş yoksa "Mikrofon bulunamadı". Seviye satırı
   (`audio-input-microphone-symbolic` / ≤%0.1'de `microphone-disabled-symbolic`), `locked` iken tüm satır
   duyarsız. Hata satırı `input.error`.
3. Ayraç; uygulama satırları ya da "Ses kullanan uygulamalar burada görünür". `server = reconnecting`
   iken bunun yerine "Ses sunucusuna yeniden bağlanılıyor…" ve tüm denetimler duyarsız.
4. Ayraç; **"Seçenekler"** açılır başlığı (chevron döner; durum oturum boyunca bellekte):
   1. "Etkin olmayan uygulamaları gizle" — `PopupSwitchMenuItem`.
   2. "Kulaklık çıkarılınca sesi kıs" anahtarı + açıklama "Kablolu veya Bluetooth kulaklık
      ayrıldığında çıkış sesini ayarlar."; açıkken "Ayrıldıktan sonraki ses" satırı: `−` düğmesi,
      sağa yaslı `NN%`, `+` düğmesi (10–100, adım 5).
   3. `sound_output_switcher` kuruluysa değiştirici bölümü (§9.4).
   4. `audio_priority` kuruluysa "Ses önceliği" açılır bölümü (§9.5).
   5. "Listedeki uygulamalar" satırı: sağda "Tümü" / "Gizli: N"; tıklayınca `app_list` için onay kutulu
      satırlar (`PopupSwitchMenuItem` değil, `Ornament.CHECK` ile `PopupMenuItem`) açılır.

Açılır kapanır bölümler `PopupSubMenuMenuItem` değil, kendi `Collapsible` bileşenimizdir (iç içe alt
menüler GNOME Shell'de desteklenmez). Aynı anda yalnızca bir satır içi seçici açık olabilir.

#### 9.2.1 Uygulama satırı (`AppRow`)

- Sol: 32 px uygulama simgesi; çalıyorsa sağ altta 8 px yeşil nokta (`.ubikit-playing-dot`).
- Üst satır: ad (orta kısaltma); sabitliyse `view-pin-symbolic`; boşluk; `view-more-symbolic` düğmesi
  (yalnızca kalıcı satırda) satır içi eylem şeridini açar: "Üste sabitle"/"Sabitlemeyi kaldır",
  "Yukarı taşı", "Aşağı taşı" (grubun ucundaysa duyarsız), "Listeden gizle". Satıra sağ tık aynı şeridi
  açar. Sağda çıkış seçici düğmesi (en çok ~9em): "Varsayılan", tüm çıkışlar (geçerli " (geçerli)"),
  kayıtlı rotanın cihazı bağlı değilse ek, işaretli "Çıkış kullanılamıyor" satırı.
- Alt satır: `Slider` `maximum_value = 2`, `overdrive_start = 1` (GNOME'un aşırı kazanç çizimi; renk
  `-barlevel-overdrive-color: #e5a50a` amber), yüzde etiketi (3.2em, sağa yaslı, tabular rakam); >%100'de
  etiket amber ve önünde `ubikit-boost-symbolic`; "%100'e sıfırla" düğmesi (`edit-undo-symbolic`, ipucu,
  tam %100'de gizli, boost'ta amber); sessiz düğmesi (`audio-volume-high-symbolic`, sessizken kırmızı
  `audio-volume-muted-symbolic`).
- Rota cihazı yoksa altta uyarı: `dialog-warning-symbolic` + "Bu cihaz geri gelene kadar varsayılan
  kullanılıyor."

#### 9.2.2 Simge çözümleme

`Shell.AppSystem.get_default()`: önce `lookup_app(key + '.desktop')`, sonra
`lookup_heuristic_basename(key)`; bulunursa `app.create_icon_texture(32)`. Yoksa `icon` adıyla
`St.Icon`; o da yoksa `application-x-executable-symbolic`.

#### 9.2.3 Canlı güncelleme

`MixerView` satırları anahtara göre tutar; yapı (satır kümesi/sırası/bölüm görünürlüğü) değişmedikçe
yalnızca değerler yerinde güncellenir (Aşama 0'ın tam yeniden çizimi sürgüyü bozardı). Bir satırın
sürgüsü sürüklenirken veya yüzdesi düzenlenirken gelen değer o satıra uygulanmaz. Sürükleme sırasında
`set_app_volume`/`set_*_volume` en çok 50 ms'de bir (sonda kesin değerle) gönderilir.

#### 9.2.4 Yüzde etiketi düzenleme (`PercentLabel`)

Tıkla → `St.Entry` (sonda "%"), metnin tamamı seçili. **Return** ve **odak kaybı** onaylar, **Esc** iptal
eder (olay `EVENT_STOP` ile tüketilir; menü kapanmaz). Ayrıştırma `mixer-model.js::parsePercent`
(çekirdekteki `parse_percent` ile aynı test vektörleri): boşluk kırpılır, sondaki `%` isteğe bağlı,
`.` ve `,` ondalık ayırıcı kabul edilir, sayı değilse veya sonlu değilse geçersiz; değer [0, max]'a
kırpılır (uygulama 200, sistem/mikrofon 100). Geçersiz → düzenleme iptal +
`global.display.get_sound_player().play_from_theme('bell', …)`. Giriş yöntemi (IME) bileşimi sırasında
Esc'i Clutter giriş yöntemi önce tükettiği için yalnızca bir sonraki Esc iptal eder.

### 9.3 Kontroller sekmesi: Mikrofonu sessize al

Keep Awake'in yanında tek satır: simge `audio-input-microphone-symbolic` / `microphone-disabled-symbolic`,
etiket "Mikrofonu sessize al" / "Mikrofonun sesini aç"; sessizken altında turuncu "Mikrofon sessizde".
Kısayol açıksa sağda biçimlendirilmiş kısayol ipucu (`formatAccelerator`: `Ctrl+Alt+Super+M`).
Tıklayınca `toggle` + OSD (§9.6). `error` durumunda Aşama 0'daki ileti + "Tekrar dene".

### 9.4 Çıkış değiştirici bölümü

"Kısayolla çıkış değiştir" anahtarı + açıklama "Çıkışları seçin; kısayol sıradaki kullanılabilir çıkışa
geçer."; açıkken kısayol ipucu satırı (değiştirmek için "Ayarlar…" → `OpenSettings("sound_output_switcher")`),
`shortcut_error` varsa uyarı, "Döngüdeki çıkışlar" başlığı ve her uygun çıkış için onay satırı
(" (geçerli)" ekli); yoksa "Çıkış bulunamadı"; `error` varsa uyarı satırı.

### 9.5 Ses önceliği bölümü

Başlık "Ses önceliği" (`view-list-ordered-symbolic`), açıklama "Cihazlar öncelik sırasıyla seçilir. Daha
yüksek öncelikli bir cihaz bağlandığında etkin olur. Etkin cihaz ayrıldığında sıradaki kullanılabilir
cihaz devralır." İki alt bölüm, aralarında ayraç: **"Çıkış önceliği"** (anahtar: "Otomatik olarak en
yüksek öncelikli çıkışa geç") ve **"Mikrofon önceliği"** ("…mikrofona geç"). Satır: sıra no, ad (bağlı
değilse ikincil renk + altında turuncu "Kullanılamıyor"), geçerli olanda vurgu kenarlığı + "Geçerli"
rozeti, sağda yukarı/aşağı ok düğmeleri. Boş: "Çıkış bulunamadı" / "Mikrofon bulunamadı".

### 9.6 Kısayollar ve OSD (`shortcuts.js`)

- Her durum güncellemesinde istenen küme hesaplanır (saf, testli):
  `mic_mute` → `ubikit-mic-mute-shortcut` (`status = running ∧ shortcut_enabled`),
  `sound_output_switcher` → `ubikit-output-switcher-shortcut` (aynı koşul).
- Ekleme: `Main.wm.addKeybinding(key, this.getSettings(schemaId), Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
  Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP, handler)`. Dönen eylem
  `Meta.KeyBindingAction.NONE` ise `invoke(feature, 'shortcut_status', {ok: false})`, değilse `{ok: true}`
  (yalnızca değiştiğinde). Kaldırma: `Main.wm.removeKeybinding(key)`. Servis erişilemezse ve `disable()`'da
  hepsi kaldırılır. Mutter anahtar değişince bağlamayı kendisi yeniler.
- Mikrofon kısayolu ve panel tıklaması: `toggle` → `outcome`'a göre
  `Main.osdWindowManager.show(-1, gicon, label)` (GNOME 46 imzası): `muted` →
  `microphone-disabled-symbolic` + "Mikrofon sessizde"; `unmuted` → `audio-input-microphone-symbolic` +
  "Mikrofon açık"; `partial_*` → `dialog-warning-symbolic` + "Bazı mikrofonlar sessize alınamadı" /
  "Bazı mikrofonlar hâlâ sessizde".
- Çıkış kısayolu: `cycle` → `switched` ise cihaz adıyla OSD (`audio-headphones-symbolic` veya
  `audio-speakers-symbolic`); `failed` ise uyarı simgesi + `error` metni; tek seçili ve zaten geçerliyse
  OSD yok.

### 9.7 Üst bar mikrofon göstergesi

`mic_mute` çalışıyor ∧ `muted` ∧ `show_indicator` iken Ubikit ikonunun yanında
`St.Icon('microphone-disabled-symbolic', .system-status-icon .ubikit-mic-muted)` görünür
(`color: #e01b24`). Durum değişince yalnızca görünürlük değişir.

## 10. Ayarlar uygulaması sayfaları

`client.rs`: proxy'ye `invoke`, `get_state`, `FeatureStateChanged` sinyali eklenir; `has_page`
`mixer`, `sound_output_switcher`, `audio_priority`, `mic_mute` için doğru döner. Canlı veri her zaman
D-Bus'tan gelir; düz `b`/`u` seçenekleri Aşama 0 deseniyle GSettings'e doğrudan bağlanır. Her sayfa
Keep Awake'teki gibi `enabled`'a bağlı "Etkin" `Adw.SwitchRow` ile başlar. Ortak bileşenler: `live.rs` (özellik durumu aboneliği), `shortcut_row.rs` (kısayol kaydedici),
`device_list.rs` (sürükle-bırak + "Yukarı/Aşağı taşı" menülü sıralanabilir liste).

- **Ses Mikseri (`mixer`)** — Vorssaint'in ayarlar modundaki mikser bölümünün karşılığı:
  "Çıkış" grubu (`Adw.ComboRow` + seviye `gtk::Scale` + `gtk::EditableLabel` yüzde), "Mikrofon" grubu
  (aynı + iletiler), "Uygulamalar" grubu (satır: simge, ad, `gtk::Scale` 0–200 ve 100'de işaret, boost'ta
  `.ubikit-boost` CSS sınıfıyla amber, düzenlenebilir yüzde, çıkış `gtk::DropDown`, sıfırla/sessiz
  düğmeleri, menü: sabitle/yukarı/aşağı/gizle; sürükle-bırak `place_app`, sabitleme sınırını geçemez),
  "Seçenekler" grubu (etkin olmayanları gizle; kulaklık koruması `Adw.ExpanderRow` + `Adw.SpinRow`
  10–100 adım 5), "Listedeki uygulamalar" `Adw.ExpanderRow` + onay satırları.
- **Çıkış Değiştirici** — "Kısayolla çıkış değiştir" `Adw.SwitchRow` (bağlı: `shortcut-enabled`),
  "Kısayol" kaydedici satırı (bağlı: `ubikit-output-switcher-shortcut`), "Döngüdeki çıkışlar" onay
  satırları (`set_selected`), uyarılar.
- **Ses Cihazı Önceliği** — iki grup; her birinde anahtar (bağlı: `output-enabled`/`input-enabled`) ve
  sıralanabilir liste (`move`); açıklama metni §9.5.
- **Mikrofonu Sessize Al** — büyük düğme "Mikrofonu sessize al"/"Mikrofonun sesini aç" (`toggle`),
  sessizken turuncu "Mikrofon sessizde", açıklama "Mikrofonunuzu tek tıkla veya kısayolla tüm uygulamalarda
  kapatır.", "Sessizdeyken üst barda göster" (`show-indicator`) + açıklama "Bu özellik mikrofonu sessize
  aldığında Ubikit simgesinin yanında kırmızı, üstü çizili bir mikrofon görünür.", "Genel kısayol"
  (`shortcut-enabled`) + kaydedici, `shortcut_error` uyarısı.
- **Kısayol kaydedici:** satır `gtk::ShortcutLabel` gösterir; tıklayınca iletişim kutusu "Yeni kısayola
  basın" — `EventControllerKey` ile yakalanır, `gtk::accelerator_valid` ile denetlenir, salt değiştirici
  veya değiştiricisiz yazdırılabilir tuş reddedilir; Esc iptal eder. Değer `as` anahtarına `[accel]`
  olarak yazılır.
- Özellik `error` iken sayfa üstünde `Adw.Banner` ileti + "Tekrar dene" (`retry`); `server = reconnecting`
  iken düğmesiz bilgi bandı "Ses sunucusuna yeniden bağlanılıyor…" ve canlı denetimler duyarsız.

## 11. Dil desteği

- Tüm yeni metinler İngilizce kaynaklı; Rust'ta `gettext`/`n_` (+ `fill` ile `{}`), JS'te `_()` (+ `%s`/`%d`
  `replace`). Yeni dosyalar `po/POTFILES`'a eklenir; `make check-po` Türkçe çevirinin **eksiksiz**
  olmasını zorlar.
- Terim sözlüğü (tutarlılık için bağlayıcı):

| İngilizce | Türkçe |
|---|---|
| Volume Mixer / Mixer | Ses Mikseri / Mikser |
| Output / Microphone / Default / (current) | Çıkış / Mikrofon / Varsayılan / (geçerli) |
| Output unavailable / Microphone unavailable | Çıkış kullanılamıyor / Mikrofon kullanılamıyor |
| Using default until this device returns. | Bu cihaz geri gelene kadar varsayılan kullanılıyor. |
| Using default until this microphone returns. | Bu mikrofon geri gelene kadar varsayılan kullanılıyor. |
| No outputs found / No microphones found | Çıkış bulunamadı / Mikrofon bulunamadı |
| Could not switch: {} | Geçilemedi: {} |
| Apps that use audio show up here | Ses kullanan uygulamalar burada görünür |
| Reset to 100% | %100'e sıfırla |
| Pin to Top / Unpin / Move Up / Move Down / Hide from the List | Üste Sabitle / Sabitlemeyi Kaldır / Yukarı Taşı / Aşağı Taşı / Listeden Gizle |
| Options / Hide inactive apps | Seçenekler / Etkin olmayan uygulamaları gizle |
| Apps in the list / All / Hidden: %d | Listedeki uygulamalar / Tümü / Gizli: %d |
| Lower volume when headphones disconnect | Kulaklık çıkarılınca sesi kıs |
| Volume after disconnect | Ayrıldıktan sonraki ses |
| Output Switcher / Switch outputs with shortcut / Outputs in cycle | Çıkış Değiştirici / Kısayolla çıkış değiştir / Döngüdeki çıkışlar |
| Select at least one available output. | En az bir kullanılabilir çıkış seçin. |
| Global shortcut / The system rejected this shortcut. Choose another one. | Genel kısayol / Sistem bu kısayolu reddetti. Başka bir tane seçin. |
| Audio Device Priority / Audio priority / Output priority / Microphone priority | Ses Cihazı Önceliği / Ses önceliği / Çıkış önceliği / Mikrofon önceliği |
| Unavailable / Current | Kullanılamıyor / Geçerli |
| Mute Microphone / Unmute Microphone / Microphone muted / Microphone on | Mikrofonu Sessize Al / Mikrofonun Sesini Aç / Mikrofon sessizde / Mikrofon açık |
| Some microphones could not be muted / …are still muted | Bazı mikrofonlar sessize alınamadı / Bazı mikrofonlar hâlâ sessizde |
| Show in the top bar while muted | Sessizdeyken üst barda göster |
| Reconnecting to the sound server… / Cannot connect to the sound server: {} | Ses sunucusuna yeniden bağlanılıyor… / Ses sunucusuna bağlanılamadı: {} |
| Loading… | Yükleniyor… |

Vorssaint'in "Mute off" HUD metni Ubikit'te "Microphone on" olur (küçük üslup farkı; anlam aynı).
Bu dokümanda tırnak içindeki arayüz metinleri Türkçe çevirilerdir; İngilizce kaynak metinler Vorssaint'in
enUS metinlerinden (R§8) türetilir ("Mac" → "your", "macOS" → "The system").

## 12. Hata yönetimi

| Durum | Davranış |
|---|---|
| Ses sunucusu başlangıçta yok | `start()` 5 s bekler → özellik `error` + "Ses sunucusuna bağlanılamadı: {}"; "Tekrar dene" |
| Bağlantı çalışırken koptu | Özellik `running`, `server: "reconnecting"`; geri çekilmeli yeniden bağlanma; eylemler `Failed`; panel/ayarlar ileti gösterir ve denetimleri kilitler |
| Yeniden bağlanma | Tam eşitleme; mixer kayıtlı kazanç/rotaları mevcut akışlara "yeni akış" kuralıyla uygular; öncelik yeni taban çizgisi kurar; mic_mute `muted` ise yeniden sessize alır |
| Varsayılan çıkış/giriş değiştirilemedi | Satır içi `error` (Vorssaint "Could not switch"); rotalar değişmez |
| Akış kazancı/taşıma başarısız (akış o an kapandı) | `NoSuchEntity` sessizce yok sayılır (akış zaten gitti); diğerleri `Failed` + `warn` |
| `pw-metadata` yok/başarısız | Varsayılan sink'e taşıma yedeği + tek seferlik `warn` |
| Kısmi mikrofon sessize alma | OSD uyarısı; durum yine `muted = true` |
| Kısayol kaydedilemedi | `shortcut_error`; panel ve ayarlar uyarı gösterir |
| Bozuk JSON ayarı | Boş kabul + `warn`; içe aktarmada tüm dosya reddedilir |
| Durum dosyası okunamıyor/bozuk | `{muted:false, claimed:[]}` + `warn` |
| Özellik kapatma/servis kapanışı | §5.4.4 ve §7.4 geri yüklemeleri; hiçbir mikrofon sessiz bırakılmaz (çökme hariç; yeniden başlayınca durumdan devam) |
| Dışarıdan `_` önekli eylem | `InvalidArgs("Bilinmeyen eylem: {}")` |

Günlük: her arka uç yazması `debug`, her hata `warn` (`journalctl --user -u ubikitd`).

## 13. Test stratejisi

### 13.1 `ubikit-core` birim testleri (`cargo test`)

Vorssaint testlerinin karşılıkları (R§1.7, R§9):

- `percent`: "75" → .75, "75%" → .75, " 75 % " → .75, "7,5" → .075, 250 → max, −5 → 0, "abc"/"NaN"/"inf"
  reddedilir; birlik = "%100'e yuvarlanan".
- `prefs`: sonlu olmayan/aralık dışı kazanç; birlik silinir; kimlik kırpma, boş, 513 karakter, kontrol
  karakteri; rota haritası yalnızca geçerli uygulama+cihaz çiftlerini tutar; bozuk JSON → boş; 1024 sınırı;
  `hidden-apps` ve `arrangement` gidiş-dönüş.
- `apps`: anahtar önceliği; kalıcı olmayan satır; olay/loopback/pipewire akışları hariç; aynı adlı
  uygulamalar anahtarla deterministik sıralanır; etkin olmayan filtresi (çalan / özel ses / rota ⇒ görünür).
- `arrangement`: ayarlanana kadar alfabetik; konuma taşıma; kapanıp açılan konumunu korur; sabitlenenler
  önde; sabitlenenler kendi içinde sıralanır; taşıma sabitleme sınırını geçmez; kaybolmuş satır düzeni
  ezemez; yeni uygulamalar hatırlanan sırayı izler; sürükleme sabitlemeyi değiştirmez.
- `switcher`: seçim sırası, sarma, bağlı olmayanı atlama, geçerli döngüde değil → ilk, tek seçili geçerli
  → başarı/no-op, hiçbiri → hata, arka arkaya basış iyimser geçerliden döner, seçim yeniden sıralama.
- `priority`: tohum sırası (geçerli > builtin > hardware > virtual); "kullanımdaki sanal cihaz yeni listeye
  önderlik eder, kurmak hiçbir şeyi değiştirmez"; yerleşim (geçerli → ilk, ilk sanalın üstü, sanal → son);
  yalnızca varsayılan değişimi olay değildir; ilk küme taban çizgisi; hedef bağlı olmayanları sırayla atlar;
  64 sınırı; ad budama.
- `headphones`: AirPods/kablolu kulaklık portu/yaygın BT adları evet; dahili hoparlör, BT hoparlör hayır;
  port türü ve form faktörü önceliği; koruma durum makinesi (kıs, aynı varsayılan için tekrar kısma yok,
  yalnızca daha yüksekse geri yükleme noktası, değer değişmişse geri yükleme yok, kulaklık dönünce
  sıfırlama, aynı sink port değişiminde geri yükleme atlanır).
- `mic`: hepsini sessize al; zaten sessiz sahiplenilmez; açma yalnızca sahiplenilenleri açar; `null` kaydı
  hepsini, boş liste hiçbirini açar; bağlı olmayan sahiplenme dönünce açılır; sessizken yeni cihaz
  sessize alınır; harici açma kuralı; RUNNING hatası kısmi, boşta hatası değil.
- `input`: tercih çözümleme üç durumu; öncelik etkinken uyku; `restorable_input` (yalnızca hâlâ
  applied ise ve özgün mevcutsa).
- `transfer`: JSON anahtarında geçersiz içerik → tüm içe aktarma reddi; geçerli içerik gidiş-dönüş.
- `runtime`: sahnelenen yazmalar çağrıdan sonra uygulanır; `stop_all` → `shutdown`; `UnknownAction` /
  `UnknownPreset`; `apply_preset` `preset-offered` yazar; `essential` yeni üyeleri.
- `catalog`: uygulanmış küme; `mic_mute.panel_tab = controls`; `side = both` olanlar.

### 13.2 `ubikitd` birim testleri (sahteler)

`Runtime<MemoryBackend>` + `FakeBackend` + `FakeScheduler` (zamanlayıcıları test elle tetikler) ile
senaryolar: yeni akışa kayıtlı kazanç; birlikte dokunmama; rota uygulama/cihaz gidip gelince geri taşıma;
evrensel geçişte `app-outputs` boşalır ve `clear_stream_target` çağrılır, kazançlar korunur; değiştiricinin
yazdığı `app-outputs` mixer'da yankı kuralıyla hedef temizlemeye dönüşür; dış kazanç benimseme ve kendi
yankısını benimsememe; gizleme sıfırlar ve dokunmaz; 500 ms gecikmeli kalıcılık; kulaklık kıs/geri yükle;
tercih edilen mikrofon + `stop()` geri yükleme; öncelik 250 ms birleştirme + 2 s yerleşim; mic sessize
al/aç/`shutdown` durum dosyası (geçici `XDG_STATE_HOME`); bağlantı kopması → `reconnecting` → düzelme;
`set_input_volume` kilidi; `PulseBackend` için saf dönüşüm yardımcıları (kanal ölçekleme, kazanç↔PA).

### 13.3 D-Bus entegrasyon testleri (özel bus)

Mevcut `dbus_api.rs` düzeni (`make test`, `UBIKIT_TEST_BUS`) aynen; servis
`UBIKIT_AUDIO_BACKEND=fake`, `UBIKIT_AUDIO_FAKE_FIXTURE`, `GSETTINGS_BACKEND=memory` ve geçici
`XDG_STATE_HOME` ile başlatılır; test `Testing.Apply/Calls` kullanır:

1. `mixer` kur → durum biçimi (§8.1 alanlarının tamamı).
2. `set_app_volume` → `Calls` kazanç yazması; `ExportSettings` `app-volumes` içerir; 1.0 → silinir.
3. `set_output` → `app-outputs` `{}` + hedef temizleme çağrıları; `fail` enjeksiyonunda rotalar korunur ve
   `output.error` dolu.
4. Değiştirici `cycle` dizisi + hiçbiri bağlı değilken `outcome.failed`.
5. Öncelik: `add_sink` sonrası ≤ 3 s içinde beklenen `set_default` çağrısı; yalnızca dış varsayılan
   değişiminde çağrı yok.
6. Mic: `toggle` sahiplenme; servis SIGTERM + yeniden başlatma (aynı `XDG_STATE_HOME`; bellek GSettings
   arka ucu kurulu listesini tutmadığından `mic_mute` yeniden kurulur) sonrası hâlâ `muted` ve yeniden
   sessize alma çağrıları.
7. `_audio` eylemi dışarıdan → `InvalidArgs`.
8. Bağlantı `disconnect`/`reconnect` → `server` alanı geçişleri.

### 13.4 Gerçek PipeWire duman testi (isteğe bağlı)

`crates/ubikitd/tests/audio_smoke.rs`, yalnızca `UBIKIT_AUDIO_SMOKE=1` iken çalışır (yoksa atlanır,
`dbus_api` korumasına benzer); `make smoke-audio` hedefi. Kullanıcının oturumundaki gerçek
pipewire-pulse'a `PulseBackend` ile bağlanır; yalnızca kendi oluşturduğu null sink/source'lara ve test
akışlarına dokunur; varsayılanları başta kaydeder, sonda geri yükler. Adımlar: bağlan + anlık görüntü;
`pw-cli create-node` ile null sink → `sinks` olayı; `pw-play --target` ile sessiz test akışı → akış olayı +
`application.id`; kazanç yaz/oku (doğrusal 0.5 ↔ PA); taşıma; `clear_stream_target` sonrası
`wpctl set-default` ile akışın yeni varsayılana geçtiği; source sessize al/aç; temizlik.

### 13.5 Eklenti testleri (`gjs -m tests/extension/run.js`)

`mixer-model.js`: boost bayrağı/amber, yüzde metni yuvarlama, sıfırla görünürlüğü, " (geçerli)" ekleri,
"Çıkış kullanılamıyor" ek satırı, "Gizli: N", `locked` duyarsızlığı, `reconnecting` görünümü;
`parsePercent` (çekirdekle ortak vektörler); `formatAccelerator`; kısayol istenen küme hesabı;
`buildPanelModel` `loading` ve mic satırı. Lint: `eslint`.

### 13.6 Ayarlar uygulaması

`has_page`, sayfa listesi, ön ayar öneri hesabı (`pending = …`), kısayol doğrulama yardımcısı birim
testleri.

`make check` = Aşama 0 tanımı + yeni testler (duman testi hariç).

## 14. Kabul kriterleri (Aşama 1 tamam)

Bu makinede (`wpctl`, `pw-cli`, `pw-play`, `pw-dump`, `pw-metadata`, `pw-link`, `jq`, `gdbus` kurulu;
`pactl` **kurulu değil**) doğrulanır. Plan, aşağıdaki yardımcıları içeren `tests/audio/pw-fixtures.sh`
betiğini ekler:

- `ubk_sink NAME DESC [EK_ÖZELLİKLER]` → `pw-cli create-node adapter '{ factory.name=support.null-audio-sink
  node.name=NAME node.description="DESC" media.class=Audio/Sink object.linger=true audio.position=[FL FR] EK }'`
- `ubk_source NAME DESC` → aynı, `media.class=Audio/Source/Virtual`
- `ubk_play APP_ID APP_NAME [TARGET]` → `$XDG_RUNTIME_DIR/ubikit-silence.wav` (python3 `wave` ile 120 s
  sessizlik) üzerinden arka planda `pw-play -P '{ application.id = "APP_ID" application.name = "APP_NAME" }'
  [--target TARGET]`; PID'i yazar
- `ubk_node PROP VALUE` → `pw-dump | jq` ile düğüm id'si; `ubk_destroy NAME` → `pw-cli destroy`
- `ubk_invoke FEATURE ACTION JSON` → `gdbus call --session … Invoke`; `ubk_state FEATURE` → `GetState`
- `ubk_cleanup` → test düğümlerini/akışlarını kaldırır, başta kaydedilen varsayılan sink/source'u geri yükler

`wpctl get-volume` akış/sink seviyesini **kübik** gösterir (§7.5).

1. `make check` temiz; `make smoke-audio` bu makinede geçer.
2. `make install` + oturum yenileme sonrası Özellik Merkezi'nde dört ses özelliği kurulabilir, `music_block`
   "Ubuntu'da desteklenmiyor"; Aşama 0'dan `essential` ön ayarlı kullanıcıya "Ön ayarınıza yeni özellikler
   eklendi…" bandı çıkar, "Kur" üçünü kurar ve band bir daha çıkmaz.
3. Mixer sekmesi: Çıkış seçicide "Built-in Audio Analog Stereo (geçerli)"; sistem sürgüsü
   `wpctl get-volume @DEFAULT_AUDIO_SINK@` ile ±%1 aynı; sürgüyü %40'a çekince `wpctl` 0.40 gösterir.
4. `ubk_play ubikit.test.b "Ubikit B"` ve `ubk_play ubikit.test.a "Ubikit A"` → 1 s içinde iki satır,
   sırası A, B (alfabetik), yeşil nokta.
5. A'yı %50 yap → `wpctl get-volume $(ubk_node application.id ubikit.test.a)` = 0.79, B = 1.00;
   `dconf read /io/github/furkan/Ubikit/features/mixer/app-volumes` `"ubikit.test.a":0.5` içerir (en geç
   1 s); %100'e sıfırla → girdi silinir, sıfırla düğmesi gizlenir.
6. A'yı %150 → sürgü ve etiket amber + şimşek; `wpctl` 1.14. A'nın sessiz düğmesi → `wpctl` 0.00, kayıt 0;
   tekrar → 1.14.
7. A'nın akışını öldürüp yeniden başlat → yeni akış 1 s içinde kayıtlı kazancı alır.
8. `ubk_sink ubikit-test-spk "Ubikit Test Speakers"`; A'nın çıkışı → bu sink: `pw-link -l` A'nın portlarını
   `ubikit-test-spk`'ya bağlı gösterir; `app-outputs` kaydı var. `ubk_destroy ubikit-test-spk` → A
   varsayılana düşer, satırda "Çıkış kullanılamıyor" + "Bu cihaz geri gelene kadar varsayılan
   kullanılıyor.", kayıt durur; sink yeniden oluşturulunca A 1 s içinde geri taşınır.
9. Mixer çıkış seçicisiyle varsayılanı `ubikit-test-spk` yap → `app-outputs` `{}`; kazançlar korunur;
   `pw-metadata -n default | grep <A-id>` hedef girdisi göstermez; ardından
   `wpctl set-default <yerleşik-id>` → A yerleşiğe geçer (sabitlenmemiş, varsayılanı izliyor).
10. "Etkin olmayan uygulamaları gizle" açıkken çalan özelleştirilmemiş B görünür kalır (corked durumu
    §13.3 testleri kapsar). A'ya "Listeden gizle" → satır kaybolur, `wpctl` A = 1.00, `app-volumes` A'nın
    değerini hâlâ içerir, altbilgi "Gizli: 1"; işaretleyince A geri gelir ve kayıtlı kazanç uygulanır.
11. B'yi sabitle → B en üstte; A'yı "Yukarı taşı" sabitlenmiş grubu geçemez; ayarlar uygulamasında
    sürükle-bırak aynı kurallarla çalışır; A ve B kapatılıp açılınca sıra korunur.
12. Kulaklık koruması: seçeneği aç (%25). `ubk_sink ubikit-test-hp "Ubikit Test Headphones"
    'device.form-factor=headphone'`, `ubk_sink ubikit-test-spk "Ubikit Test Speakers" 'priority.session=3000'`;
    `wpctl set-volume <spk> 0.8`; Mixer'dan varsayılanı `ubikit-test-hp` yap; `ubk_destroy ubikit-test-hp`
    → WirePlumber varsayılanı `ubikit-test-spk`'ya alır ve `wpctl` spk = 0.25. Kulaklığı yeniden oluşturup
    varsayılan yap → spk 0.80'e döner. Aynı deneyde kulaklık dönmeden önce spk'yı elle 0.5 yaparsanız
    0.5 kalır.
13. Çıkış değiştirici: "Kısayolla çıkış değiştir" aç → boş seçim geçerli çıkışı seçer; iki test sink'i
    seç; `<Ctrl><Alt><Super>s` → varsayılan seçim sırasıyla döner ve sarar, her basışta cihaz adlı OSD;
    rotalar silinir. Seçili sink'ler yok edilince basış "En az bir kullanılabilir çıkış seçin." OSD'si ve
    panel uyarısı verir.
14. Ses önceliği: kurulunca listeler geçerli cihaz başta tohumlanır, varsayılan değişmez. `ubk_sink
    ubikit-test-x "Ubikit Test X"` → ~2 s sonra listenin sonuna eklenir (kartsız → sanal katman); panelde
    "Yukarı taşı" ile 1. sıraya al → 0.25 s içinde varsayılan olur. `wpctl set-default <yerleşik>` → değişmez
    (elle seçim kalır). X'i yok edip yeniden oluştur → 0.25 s sonra X varsayılan.
15. Mikrofonu sessize al (yerleşik mikrofon bu makinede zaten SESSİZ): `ubk_source ubikit-test-mic
    "Ubikit Test Mic"`; kısayolu aç, `<Ctrl><Alt><Super>m` → test mikrofonu `wpctl` `[MUTED]`, OSD
    "Mikrofon sessizde", üst barda kırmızı mikrofon; sessizken `ubk_source ubikit-test-mic2 …` → hemen
    sessiz; `systemctl --user restart ubikitd` sonrası hâlâ sessiz + gösterge; tekrar kısayol → test
    mikrofonları açılır, **yerleşik mikrofon sessiz kalır** (sahiplenilmemişti). `wpctl set-default
    <ubikit-test-mic-id>` yapıp yeniden sessize al; sonra `wpctl set-mute <ubikit-test-mic-id> 0` → Ubikit
    tamamen "açık" durumuna geçer (test-mic2 de açılır), gösterge kaybolur. Sessizken özelliği kapatınca
    (sayfadaki "Etkin" anahtarı) veya kaldırınca hiçbir test mikrofonu sessiz kalmaz.
16. Tercih edilen mikrofon: Mixer'da `ubikit-test-mic` seç → varsayılan source olur; yok et → seçicide
    "Mikrofon kullanılamıyor" + ileti; yeniden oluştur → yeniden varsayılan. Mixer'ı kaldır → özgün
    varsayılan source geri gelir (arada elle değiştirilmediyse). Ses önceliği giriş açıkken seçici
    geçerli girişi gösterir ve seçim doğrudan uygulanır.
17. `systemctl --user restart pipewire-pulse` → panelde kısa süre "Ses sunucusuna yeniden bağlanılıyor…",
    5 s içinde normale döner; A'nın kayıtlı kazancı yeniden uygulanmış.
18. `LANGUAGE=tr` ile panel, OSD'ler ve ayarlar sayfalarında İngilizce metin kalmaz; `make check-po` geçer.
19. Devir işleri: panel ilk açılışta "Yükleniyor…" gösterir (servis kapalıyken değil);
    `OpenSettings` sonrası `systemctl --user list-units 'app-io.github.furkan.Ubikit-*'` kapsamı gösterir;
    `systemd-run`'ın başarısız olduğu durumda `journalctl --user -u ubikitd` uyarı içerir;
    `uninstall.sh` açık ayarlar penceresini kapatır; `Invoke("mixer","nope","{}")` hatası Türkçe.
20. Hiç akış yokken mixer kurulu servis 60 s boyunca boşta kalır (`pidstat -p $(pidof ubikitd) 60 1`
    %CPU < 0.1); dört ses özelliği de kaldırılınca `wpctl status` "Clients" listesinde Ubikit yoktur.

## 15. Karar günlüğü

| # | Karar | Gerekçe |
|---|---|---|
| D1 | Uygulama satırı doğrusal genlik (%200 = +6 dB), sistem/mikrofon GNOME kübik ölçeği | Satır ses yüksekliği Vorssaint'le birebir; sistem sürgüsü GNOME hızlı ayarlarıyla birebir |
| D2 | PA protokolü + tek istisna `pw-metadata -d` ile hedef temizleme (yedek: varsayılana taşıma) | WirePlumber 0.4 taşınan akışı sabitler; PA protokolü meta veriyi silemez, "rotaları sil" ancak böyle doğru çalışır |
| D3 | Haritalar/düzen `s` içinde JSON; çekirdek `KeyType` kümesi değişmez | Dışa/içe aktarma ve tip modeli aynı kalır; içerik özellikte ve içe aktarmada doğrulanır |
| D4 | Sıralı kimlik listeleri (`devices`, `*-devices`) `as` | Doğal GSettings tipi; JSON'a gerek yok, dconf'ta okunur |
| D5 | Kısayol bayrakları (`shortcut-enabled`) Ubikit'in `enabled`'ından ayrı, varsayılan kapalı | Vorssaint varsayılanı kapalı; `enabled` Aşama 0'daki genel özellik anahtarı olarak kalır ve D-Bus'tan değiştirilemez |
| D6 | Dış akış kazanç değişiklikleri benimsenir, taşımalar benimsenmez | Linux'ta akış kazancı GNOME/pavucontrol'le paylaşılan tek düğmedir; benimsemek satırı doğru tutar. Taşımayı benimsemek cihaz kaybındaki otomatik yedeği rota sanırdı |
| D7 | Mikrofon sessizlik durumu GSettings'te değil `~/.local/state/ubikit/mic-mute.json`'da | Tercih değil çalışma durumu; dışa aktarılıp başka makinede mikrofonları kısmamalı; ayar yankısı döngüsü olmaz |
| D8 | Mikrofon yalnızca sessiz bayrağıyla kısılır, seviye hiç değişmez | PA'da her source'un sessiz bayrağı vardır; Vorssaint'in seviye/kanal kaydı yalnızca anahtarsız cihazlar içindi |
| D9 | Boost sınırlayıcısız | PipeWire 1.0.5 filter-chain'de limiter yok, LADSPA limiter kurulu değil; amber + şimşek uyarısı korunur |
| D10 | Aynı anahtarlı akışlar tek satır | Vorssaint yardımcı süreçleri sahibi uygulamaya toplar; Linux'ta `application.id`/ikili bunun karşılığı |
| D11 | Gizlemek canlı akışları %100 + varsayılana döndürür | "Gizli uygulama dokunulmadan çalar" kuralı; aksi hâlde WirePlumber eski kazancı hatırlayıp uygulardı |
| D12 | Çıkış değiştiricide cihaz adlı OSD | Vorssaint'te varsayılan açık Dynamic Island cihaz uyarısı gösterir; Aşama 10'a (Dynamic Island) kadar en yakın karşılık GNOME OSD |
| D13 | Sahiplenilmiş source dışarıdan açılırsa sahiplenme düşer; varsayılan source ise tam açma | GNOME'un kendi mikrofon tuşuyla kavga etmemek ve göstergenin doğru kalması; macOS'ta karşılığı yok |
| D14 | Panelde sürükle-bırak yok, "Yukarı/Aşağı taşı" var; sürükle-bırak ayarlar uygulamasında | GNOME Shell açılır menüsünde DnD kırılgan; Vorssaint'in erişilebilirlik eylemleri aynı sonucu verir |
| D15 | Seçenekler/seçiciler için kendi `Collapsible`/`InlinePicker` bileşenleri | Shell iç içe alt menüyü desteklemez; Vorssaint'in Seçenekler içindeki öncelik açılırı iç içedir |
| D16 | `mic_mute` Kontroller sekmesinde | Vorssaint'te hızlı geçiş kutucuğu; Ubikit'te hızlı geçişlerin yeri Kontroller (Keep Awake gibi) |
| D17 | `essential` ön ayarına değiştirici + mic eklendi; `preset-offered` ile tek seferlik öneri | Vorssaint'in varsayılan kurulu ses seti; Aşama 0'da söz verilen öneri mekanizması |
| D18 | Özellikler `ctx.set()` ile sahnelenmiş yazma yapar; yankı kuralı `last_seen` | Çekirdek sahipliğini bozmadan özelliklerin ayar kalıcılığı; gecikmeli yazma ile dış değişikliği ayırt eder |
| D19 | Tek paylaşılan `AudioHub`, ilk edinimde bağlanır, son bırakışta kopar | Vorssaint'in paylaşılan cihaz gözlemcisi; hiç ses özelliği yokken sıfır bağlantı/enerji |
| D20 | Sahte arka uç D-Bus testleri için ortam değişkeniyle seçilir + `Testing` nesnesi | Gerçek sunucu olmadan uçtan uca test; gerçek kurulumda nesne yoktur |
| D21 | Kısayol anahtarları `ubikit-` önekli | Mutter tuş bağlama adları küresel tek ad uzayındadır |
| D22 | `pa_v14` özelliği | Port türü (kulaklık tespiti) ve kullanılabilirlik bilgisi; sistemdeki libpulse 16.1 destekler |
| D23 | Kapsam adı `app-io.github.furkan.Ubikit-<8 hex>.scope`, dilim verilmez | XDG biçimi; PID önceden bilinemez ve aynı servisten iki açılış çakışmamalı; bu makinede `app-graphical.slice` yok |
| D24 | Servis kapanışında mixer akışları %100'e döndürmez (yalnızca özellik kapatılınca/kaldırılınca) | Servis yeniden başlatmalarında (güncelleme, çökme kurtarma) boost'lu/kısık akışlarda ani ses sıçraması olmasın; oturum kapanışında akışlar zaten biter |

### Bilinen farklar (Vorssaint'le birebir eşlenemeyenler)

- **Boost sınırlayıcı yok** (D9): %100 üstünde yüksek pasajlar kırpılabilir.
- **Sessiz ama bağlı uygulamalar:** Linux'ta satır yalnızca uygulamanın açık bir çıkış akışı varken
  vardır; akışını boşta kapatan uygulamalar (ör. bazı tarayıcılar) çalmadıkları sürece listede görünmez
  (kayıtlı ayarları ve sıraları korunur).
- **Dahili ses kartında jak (port) değişimi:** kulaklık koruması kısar, ancak kulaklık geri takıldığında
  hoparlör seviyesi geri yüklenmez (aynı sink, farklı port; §5.1.7).
- **Bluetooth profil değişimi** (A2DP ↔ HFP) sink adını değiştirebilir; öncelik/döngü listeleri bunu
  ayrı cihaz olarak görür.
- **Servis kapanışı:** Vorssaint çıkışta uygulamaları dokunulmamış bırakır; Ubikit servis kapanışında
  akış kazançlarını korur (D24), yalnızca özellik kapatılınca/kaldırılınca %100'e döndürür.
- **Yarış:** kulaklık ayrılınca WirePlumber önce kendi seçtiği cihaza geçer, öncelik 250 ms sonra
  düzeltir; koruma ilk geçişe göre çalışır (Vorssaint'te de aynı sıra).
- "Sistem sesleri" seçici, ince ses adımları, Finder satırı, bypass listesi, AirPlay, ses HUD'u taşınmadı (§1).

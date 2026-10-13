# Vorssaint Sound features: behavioral spec for Ubikit Phase 1

Source: `/home/furkan/claude-projects-new/vorssaint-ref`. Path prefixes used below:
`V/` = `Sources/Vorssaint/`, `T/` = `Tests/`. Line numbers refer to those files. Strings quoted are the `enUS` ones
(`V/Core/Localization.swift` lines ~2984-3030, 2594-2602, 3336-3344, 3424-3425; `V/Core/FeatureStrings.swift:125`;
`V/Core/FeatureHubStrings.swift` ~294-349).

## 0. Headline findings (read first)

1. **`audioPriority` is NOT per-app output routing.** It is "Audio device priority": two ordered lists (outputs and
   microphones) of device UIDs; the system default device is automatically switched to the highest-ranked
   *connected* device whenever a device connects or disconnects (`V/Services/Audio/AudioPriorityService.swift`).
   Hub title "Audio device priority", desc "Automatically use your preferred audio devices", panel title "Audio priority".
   Ships NOT installed (`installedByDefault == false`, `V/Core/FeatureCatalog.swift:486`).
2. **Per-app output routing is part of `mixer`**: each mixer row has an output picker (README "Per app output": "Play
   music through speakers while a call uses your headset"). Stored in `appOutputDevices`.
3. `MixerPercentKey` (`T/MixerPercentKeyTests.swift`) is only about **Esc handling in the editable percent field**
   (not percent keyboard shortcuts). Details in 1.1.
4. Sound group = `mixer, soundOutputSwitcher, audioPriority, micMute, musicBlock` (`V/Core/FeatureCatalog.swift:112`).
   Installed by default: mixer, soundOutputSwitcher, micMute, musicBlock. Not installed: audioPriority.
5. "Preferred input" and "input level" live in the **mixer panel**, not in micMute. micMute is only the
   mute-all toggle (button/shortcut/menu-bar badge). The README bullet "Microphone tools" bundles all three.
6. Keyboard behaviour: there are no arrow/percent keyboard shortcuts for rows. Sliders are native macOS sliders
   (continuous, arrow keys handled by the OS control). Percent is typed into a text field after clicking the label.
   Finer system volume steps are a separate option ("Use finer volume steps", needs Accessibility; macOS-specific,
   media-key tap).

---

## 1. `mixer`: Volume mixer

### 1.1 What the user sees

Presented as a section titled **"Volume mixer"** in the menu-bar panel (tab with a "sliders" icon) and as a card in
Settings (`MixerSection(settingsMode: true)`, `V/UI/MenuPanel/MixerSection.swift`, `V/UI/Settings/GeneralToolSettings.swift:37`).
Screenshot: `docs/assets/readme/panel-mixer.png`.

Vertical layout of the section (`MixerSection.mixerControls`, lines 58-83):

1. **Audio devices block** (3 sub-blocks, each with a small secondary-color label + icon on the left and a
   164 pt menu-picker on the right):
   - **"Output"** (icon speaker.wave.2.fill). Picker lists output devices that can be the system default; the current
     one is suffixed `(current)` (`mixerOutputCurrent`). Choosing one switches the *system default output* (and
     clears all per-app routes, see 1.3). Below the picker, when the device has software volume: a system-output
     slider (0-100 %, speaker icon becomes `speaker.slash.fill` if muted or <=0.1 %) plus a 36 pt click-to-edit
     percent label. If no devices: message "No outputs found". If current output is unknown: picker shows
     "Output unavailable".
   - **"System sounds"** (bell icon): picker to "Choose where alerts and sound effects play" (macOS-only concept of
     a separate alert device; on Linux probably skip or map to PipeWire event sounds).
   - **"Microphone"** (mic.fill): picker with first entry **"Default"** then input devices (current suffixed
     `(current)`). Below: input-level slider 0-100 % + 36 pt percent label, icon `mic.slash.fill` at <=0.1 %; the
     whole row is disabled while the microphone is muted by micMute. Only shown when the effective input device
     has a settable volume. Messages: "No microphones found" / "Using default until this microphone returns." /
     "Microphone unavailable" (picker row when preferred device is gone) / "Could not switch: %@".
   - Error line for failed output switch: "Could not switch: %@" with a warning triangle.
2. Divider, then one of: `mixerUnavailable` ("Available on macOS 14.4 and later"), permission hint
   (`mixerPermissionBody`: "To adjust per-app volume, allow “Screen & System Audio Recording” in System Settings.
   Audio is never recorded." + button "Open System Settings…"), empty label **"Apps that use audio show up here"**,
   or the app rows.
3. Divider, then a collapsible **"Options"** disclosure (`keepAwakeOptions` string reused; chevron rotates) holding
   `MixerOptionsControls` (see 1.5).

**App row** (`MixerRow`, lines ~870-1110), height ~2 lines, 10 pt spacing:

- Left: **32x32 pt app icon** (the responsible app's icon). A small **green dot** (8 pt, bottom-right) when the app
  is playing sound right now (`isRunningOutput`).
- Top line: app name (11.5 pt medium, truncated middle); a `pin.fill` glyph if pinned; flexible spacer; a
  borderless `...` (ellipsis) menu with the pin action (only if the row has a persistence id); a **112 pt output
  picker** (menu): "Default" (system default), every output device (current suffixed `(current)`), an extra
  "Output unavailable" row if the saved device is not currently listed, and (macOS 27 only) "Choose AirPlay
  speaker…" (skip on Linux).
- Bottom line: **slider** (0..200 %), **percent label** (right-aligned, 42 pt, monospaced digits), a
  **reset button** (`arrow.counterclockwise`, tooltip "Reset to 100%", invisible/disabled when the row reads exactly
  100 %), and a **mute button** (speaker icon; red `speaker.slash.fill` at <=0.1 % volume).
- **Boost styling**: when displayed percent > 100 the slider tint and the percent text turn **amber/orange**, a
  `bolt.fill` glyph precedes the number, and the reset icon is amber too. At <=100 % normal accent tint.
- Under the sliders, when the saved output device is gone: warning line "Using default until this device returns."
  (`mixerOutputFallback`), icon speaker.badge.exclamationmark.
- **Bypassed apps** (Zoom, DAWs, see 1.3): row shown but no picker/slider; caption **"This app manages its own audio."**
- **Right-click / context menu** on a row: Pin to Top / Unpin, divider, **"Hide from the list"**.
- **Accessibility actions**: "Move Up"/"Move Down" (reorder).
- Reordering by mouse: **hold Command and drag** a row (tooltip `arrange`: "Hold Command and drag to reorder"). Drop
  top half = insert above, bottom half = below. Cannot cross the pinned/unpinned boundary.

**Percent label editing** (`EditableVolumePercent`, `MixerPercentNativeTextField`): click the label -> turns into a
small text field with a trailing "%" with all text selected; typing replaces it. **Return** commits; **loss of focus**
commits; **Esc cancels** (restores display, no change). Invalid text -> system beep, edit cancelled. Esc rules
(`T/MixerPercentKeyTests.swift`, `MixerFeatureTests.swift:33-67`):
- Esc in another window of the app (e.g. Settings) does not cancel the editor and is passed on.
- Esc with no key window / field detached never cancels.
- While an IME is composing (marked text), Esc belongs to the IME; only the next Esc cancels.
- Parse: trims whitespace, optional trailing `%`, locale decimal separator accepted, non-numbers and non-finite
  rejected; value **clamped to [0, max]** where max is 200 for an app row and 100 for system output/mic (also
  negative -> 0). (`MixerRoutingSupport.volumeFraction`, line 325.)

**Glass slider variant** (macOS 26 only; accessibility increment/decrement = **+/-5 %**, line ~1390). Native slider
otherwise (continuous, no step).

### 1.2 Settings keys (mixer)

| Key | Type | Default | Meaning |
|---|---|---|---|
| `appVolumes` | `[String: Double]` bundle-id-or-name -> 0...2 | absent | Per-app gain. 1.0 = 100 %. An entry is **removed when volume is unity** (|v-1|<0.005) (`persistVolume`, AppVolumeMixer:1868). Sanitized: non-finite -> 1; clamp 0...2 (`Defaults.sanitizedAppVolume`, Defaults:2609) |
| `appOutputDevices` | `[String: String]` app id -> device UID | absent | Per-app output route; UIDs trimmed, <=512 chars, no control chars (Defaults:2634, MixerRoutingSupport:~330) |
| `mixerHideInactiveApps` | Bool | false | "Hide inactive apps" (see 1.3) |
| `mixerHiddenApps` | `[id: displayName]` | absent | Apps removed from list via "Hide from the list". Finder entry never stored here |
| `mixerShowFinder` | Bool | true | Finder row visibility (Finder is special-cased; always gets a persistent row for Quick Look audio) |
| `mixerAppArrangement` | JSON String `{"order":[ids],"pinned":[ids]}` | "" | Pin + custom order (`MixerAppArrangement`, MixerRoutingSupport:883). Invalid JSON falls back to empty; duplicates/empties dropped |
| `mixerLowerVolumeOnHeadphonesDisconnect` | Bool | false | See section 3 |
| `mixerHeadphonesDisconnectVolumePercent` | Int | 25 (min 10, max 100) | See section 3 |
| `preciseVolumeRollerEnabled` | Bool | false | "Use finer volume steps" (macOS media-key tap; Linux: not portable, optional) |
| `monitorShowMixer` | Bool | true | Whether the mixer section is shown in the menu panel |
| `mixerUniversalOutputDevice` | retired | removed on launch (Defaults:1971) | ignore |
| `preferredInputDevice` | String UID | absent | Preferred mic (see 4) |
| `notchVolume` | Bool | true | Dynamic Island volume HUD (macOS-only; skip) |

Per-app volume/route keyed by **bundle id** (rowID == persistenceID). For processes without a bundle id the key is
the **display name** ("the only handle that survives a relaunch"); two same-named processes are separate rows that
share the saved volume; a process with neither is listed and adjustable for the session but writes nothing
(`MixerRoutingSupport.rowIdentity`, line 522; test lines 759-778). Pid-fallback names are never saved.

### 1.3 Behaviour rules

**Volume range.** 0...200 % (`AppVolumeMixer.maxVolume = 2.0`, AppVolumeMixer:80). 100 % = untouched passthrough;
>100 % = boost. **System output and microphone sliders are 0...100 %** (maximum 1).
No step quantization on sliders; typed value any real number in range, shown rounded to integer percent.
UI reads `Int((volume*100).rounded())`; "unity" is "rounds to 100 %" so reset hides exactly at 100 %.

**Which apps are listed.** Every *regular GUI app that holds an audio connection* (each CoreAudio process object
resolved to its responsible regular app; helpers and browser audio processes are billed to the owning app; the parent
chain is walked up to 6 levels), **not only apps currently playing**; apps appear before they play and stay between
sounds. The app's own process is excluded. The green dot marks apps actually emitting (`kAudioProcessPropertyIsRunningOutput`).
A row disappears when the app quits or releases its audio connection. Plus a persistent Finder row (unless hidden).
Default order = **alphabetical by display name (localized case-insensitive), tie-break by id**
(`displayOrderedBefore`, line 730) then user arrangement: pinned apps first, in their saved order; then
unpinned in saved order; apps with no saved rank keep the alphabetical order after ranked ones. Missing/closed apps keep
their slot; a reorder only rewrites slots of currently visible apps in that pin group. Test cases (`MixerFeatureTests` 910-966):
alphabetical until arranged; move to position; closing/reopening preserves position; pinned lead; pinned can be
rearranged independently; reordering does not cross pin boundary; vanished row cannot overwrite saved arrangement; new apps follow remembered order;
dragging does not silently pin/unpin; arrangement is exported/imported in settings backups including absent apps.
Move Up/Down moves by one among visible rows of the same pin group.

**Hide inactive apps** (`shouldShowApp`, MixerRoutingSupport:314): off = show all. On = hide a row unless it is
playing, OR its volume is not unity, OR it has a saved output route. So idle uncustomized rows are hidden, but a
row with a custom volume/route can never be hidden by this filter. Row appears as soon as the app starts playing.

**Hidden apps (issue #300).** "Hide from the list" stores `id -> name`; hidden app never gets a row and is **never
tapped, so it plays untouched** (saved volume/route retained for when it returns). Options footer row "Apps in the
list" -> "All" or "Hidden: N" -> expands to a checkbox per app (all known apps: visible checked, hidden unchecked,
alphabetical, hidden ones remain listed even when not running; rows with no persistence id are disabled).

**Boost/limiter.** Gains above 1 pass through a peak limiter (ceiling 0.944 ~ -0.5 dBFS, instant attack, 160 ms
release; all channels share one gain) so loud boosted audio is not clipped into crackle (`V/Services/Audio/BoostLimiter.swift`;
tests lines 1032-1268). Quiet passages get the full boost; samples under the ceiling are bit-identical. A
**lookahead** limiter variant is used in realtime engines. Linux note: PipeWire has no tap equivalent of this; a
boosted stream needs the limiter in a filter-chain or an LV2/`module-filter-chain` limiter, or cap the boost.

**Mute.** Row mute button: if volume > 0.001 -> remember `lastAudibleVolume[row]` and set volume to 0; else restore
the remembered volume (default 1.0 if none) (`toggleMute`, AppVolumeMixer:902). "Mute" therefore is volume 0, stored
in `appVolumes` as 0 (persisted). `lastAudibleVolume` is session-only (not persisted). System output slider has real
mute (see 1.6).

**Persistence across app restarts.** Volume and route are saved per bundle id (or name), applied automatically
the next time the app creates an audio connection ("applies saved volumes to newcomers"). Unity values are deleted
from storage. Saved route to a device that is absent is **kept** and shown as "Output unavailable"/"Using default
until this device returns."; playback falls back to the system default meanwhile.

**Tapping rule (when sound is actually modified).** An app is processed only if the user adjusted its volume
(!=100 %) or chose its output; merely listing never taps (`rowMayBeTapped`, line 486; tests 449-466). Volume 100 % +
no route = untouched. An explicit route at 100 % is still enforced even if the route equals the system default
(some games keep an old device open). A saved route to an unavailable device falls back to untouched default
playback at unity.

**Apps excluded from processing but still listed** ("bypassed", `bypassesProcessTap`, line 707): Zoom (bundle
`us.zoom.*`, names "zoom", "zoom.us", "zoom workplace") and pro-audio hosts (Logic, GarageBand, MainStage, Ableton,
Pro Tools, Reaper, Steinberg, Studio One, Bitwig, FL Studio, Digital Performer). Volume pinned at 1, no routing
saved. macOS-tap specific; on PipeWire there is no need, per-stream volume is non-invasive.

**Device change behaviour.**
- Output device list refresh: devices alive, not hidden, with output streams; sorted default-first, then by name, then
  uid. The app's own private aggregates are never listed. Refreshes are coalesced (200 ms) and one HAL read at a time.
- Choosing the **system output** (picker or the output-switcher shortcut, "universal" switch): writes the default
  output device; on success **clears ALL saved per-app routes** (`appOutputDevices` removed) while **preserving all
  volumes**; a failed switch keeps routes and volumes (`preferencesAfterUniversalOutputSwitch`, MixerRoutingSupport
  :~245; tests `MixerFeatureTests` 124-134, `MixerUniversalRoutingTests`). Priority-driven switches
  (`setPriorityOutputDeviceUID`) do NOT clear per-app routes.
- A per-app route to a device that disappears: row shows fallback message; plays at default.
- When the audio environment changes the mixer rebuilds its processing for the new target before dropping the old
  one so the app never briefly plays unprocessed. (Implementation detail: macOS-specific; not needed on PipeWire.)
- Wake from sleep re-validates processing; a stalled engine gets exactly one replacement then fails open (untapped).

**Level compensation for multi-channel outputs** (macOS-only tap issue, FB13479345): skip.

### 1.4 Notifications / HUDs
None in the mixer itself except inline messages. Dynamic Island shows a volume HUD (`notchVolume`) = macOS-specific.
Required permission: "Screen & System Audio Recording" (audioCapture) + Accessibility for finer steps
(`FeatureCatalog.swift:381`). Hub explanation string: "Lets the mixer adjust each app’s volume, the Dynamic Island
bars follow the music and screen recordings include the Mac’s sound." (no Linux permission needed).

### 1.5 Options disclosure (inside the mixer)
`MixerOptionsControls` (MixerSection.swift:~540-800), top to bottom:
1. "Hide inactive apps" switch (secondary 10 pt label + mini switch).
2. **Headphone protection** checkbox "Lower volume when headphones disconnect" + caption "Adjusts output when wired or
   Bluetooth headphones disconnect." + (when on) stepper "Volume after disconnect" 10...100 step 5 with a right-aligned `NN%`.
3. **Finer volume steps** checkbox "Use finer volume steps" + caption "Turns volume wheels and keys into smaller system volume
   steps." (error: "Could not listen for volume keys.").
4. In the panel (not Settings): Output switcher controls (section 2) if that feature is installed; Audio priority
   disclosure (section 5) if installed.
5. "Apps in the list" footer (section 1.3).

### 1.6 System output volume (non-per-app)
System slider writes the default device's volume, clamped to [0,1]; raising above 0 clears a mute. Keys
(media keys with the Dynamic Island) mute when a step reaches/crosses zero and the next positive step unmutes;
an output with mute but no software volume toggles mute only; non-finite never reaches the driver
(`T/MixerOutputAdjustmentTests.swift` 58-326). Mostly macOS HID plumbing; for Linux just wpctl/pactl volume + mute.

### 1.7 Edge cases encoded in tests (mixer)
- Non-finite stored/typed volume -> unity (`MixerFeatureTests` 29).
- Percentage: "75" -> .75, "75%" -> .75, 250 -> clamped to max, -5 -> 0, "abc"/NaN rejected (33-51).
- UIDs: whitespace trimmed, empty ignored, control chars rejected; route map keeps only valid app+device ids (94-109).
- Output switcher / universal switch semantics (117-160, section 2).
- Same-named apps order deterministically by id; identically named devices by uid (982-1000).
- Hidden: Finder visibility toggle independent; hiding Finder leaves others; named apps hide; id-less rows never hideable;
  hidden map drops Finder entry (812-845).
- Pin/order/backup rules (910-977), including "backup rejects an arrangement with the wrong storage type".
- Hide-inactive filter rules (421-446).
- AirPlay entry (macOS 27) is a per-app-only route, never a system/priority output (skip on Linux).

---

## 2. `soundOutputSwitcher`: Output switcher

### 2.1 What the user sees
- A card titled **"Output switcher"** in Settings (page "General"/sound section anchor), and a checkbox inside the
  mixer panel's Options when the feature is installed (`SoundOutputSwitcherControls`, MixerSection.swift:~685-790).
- Checkbox **"Switch outputs with shortcut"** (default off) + caption **"Choose outputs and use the shortcut to move to
  the next available one."**
- When enabled: a shortcut recorder row (role `.soundOutputSwitcher`, default **Control+Option+Command+S**; macOS
  Carbon hotkey id 4) and a list **"Outputs in cycle"**: one checkbox per output device that can be a default output
  (current marked `(current)`), "No outputs found" when empty.
- Messages: "macOS rejected this shortcut. Choose another one." (`shortcutUnavailable`, registration failure);
  **"Select at least one available output."** when the last switch failed (no selected device is connected).
- No HUD or notification on switching; the new device just becomes default (the mixer picker updates). (The Dynamic
  Island separately may show a device alert.)
- Enabling the checkbox with an empty selection auto-selects the current output (if it is in the eligible list).

### 2.2 Keys
| Key | Type | Default | Meaning |
|---|---|---|---|
| `soundOutputSwitcherEnabled` | Bool | false | Registers the global hotkey |
| `soundOutputSwitcherShortcut` | String (storageValue) | Ctrl+Opt+Cmd+S | The shortcut |
| `soundOutputSwitcherDeviceUIDs` | `[String]` ordered UIDs | absent (removed when empty) | Devices in the cycle. Deduped, order kept, trimmed; sanitized by `Defaults.sanitizedSoundOutputSwitcherDeviceUIDs` (Defaults:2642) |

### 2.3 Behaviour (cycle rules)
`nextSelectedOutputDeviceUID` (MixerRoutingSupport:425):
- Candidates = selected UIDs that are valid, currently available and eligible as default output, deduped, in **selection order**.
- None available -> nothing happens, and the call **fails** (UI shows "Select at least one available output."), unless a
  selected one is available but is already the only/current one (then success, no switch: test
  `SoundOutputSwitchTests`: "the only selected output already playing is not reported as a failed switch").
- Current not in the cycle -> goes to the **first** candidate.
- Current in cycle -> next candidate, **wraps** around.
- Unavailable devices in the selection are skipped. Devices that cannot be a system default (the per-app AirPlay
  entry) are skipped.
- Selection order in the UI list: stored selection is re-sorted by the *visible device order*, with unavailable
  selected UIDs kept after (MixerSection selectionBinding).
- Successive presses cycle from the just-chosen output without waiting for the OS refresh (`currentOutputDeviceUID`
  set optimistically; test "successive shortcut presses cycle from the chosen output").
- The switch is the "universal" one: **clears per-app routes**, keeps per-app volumes (see 1.3).

### 2.4 "Lower volume when headphones disconnect"
Belongs to the mixer options (section 3), not to the switcher; the README bundles them under "Output switcher".

---

## 3. Headphone-disconnect protection (mixer option)

Keys: `mixerLowerVolumeOnHeadphonesDisconnect` (Bool, false), `mixerHeadphonesDisconnectVolumePercent` (Int, 25,
clamp **[10, 100]**, step 5 in UI; stored values < 10 migrate to 25 on launch, since the first release stored 0 and
silenced speakers; `Defaults.migrateSilentHeadphonesDisconnectVolume`, Defaults:2627; tests 70-90).
Rule (`loweringOutputVolumeIfHeadphonesDisconnected`, AppVolumeMixer:1538), evaluated on every device-list/default
refresh comparing previous vs. new snapshot. Lower to X % **only if all hold**:
1. option enabled;
2. the **previous default output was headphones**;
3. no device with the same UID is still present as headphones;
4. the **new default output exists and is NOT headphones**;
5. we have not already lowered for this same new default UID (`lastAutomaticLoweredOutputUID`, reset whenever a headphone
   output becomes default again).
Action: set the new default output's volume (absolute) to `percent/100`. It does this even if the speakers were
already quieter, but only *remembers a restore point* if the previous volume was **greater** than the new one.
**Restore**: when a headphone device becomes the default again (or on app quit/feature teardown), the speakers are
restored to the saved level **only if their current volume is still the value the app applied** (|cur - applied| < 0.005);
if the user changed it in the meantime the user's choice wins.
Headphone detection is **by name heuristic** (`outputLooksLikeHeadphones`, MixerRoutingSupport:444): lowercased,
diacritic-folded, non-alphanumerics -> spaces, then substring match against: headphone(s), headset, earphone(s),
earbud(s), airpod(s), earpod(s), galaxy buds, pixel buds, beats, bose qc, sony wh, sony wf, jabra, soundcore; haystack =
device name + uid + data-source name (e.g. "Headphones" jack data source). Tests: AirPods yes; wired headphone data
source yes; common BT names yes; built-in speakers no; BT speakers no (`MixerFeatureTests` 163-179).
Linux mapping hint: PipeWire/Pulse exposes port names ("Headphones" vs "Speaker") and `device.form-factor`
(`headphone|headset|speaker`); prefer those over name heuristics, keep the heuristic as fallback.

---

## 4. `micMute` + microphone tools

### 4.1 Mic mute (all microphones) UI
- **Quick toggles tile** in the menu panel (`QuickTogglesSection.swift:194`): title **"Mute microphone"** /
  **"Unmute microphone"**, caption **"Cuts the Mac’s microphone with a click or shortcut, across every app."**,
  icon `mic` / `mic.slash.fill`, optional shortcut hint. Tile visibility key `panelUtilityMicMute` (Bool, default true).
- **Settings section "Mute microphone"** (`V/UI/Settings/QuickToolsSettings.swift:103-139`): a button (same label/icon),
  an orange line **"Microphone muted"** with `mic.slash.fill` while muted, caption, a toggle **"Show in the menu bar
  while muted"** + caption **"A red crossed-out mic appears beside the app’s icon in the menu bar while this feature
  mutes it."**, a toggle **"Global shortcut"** + shortcut recorder, and the warning "macOS rejected this shortcut.
  Choose another one." on registration failure.
- **Menu-bar indicator**: status icon gets a crossed-out mic badge (orange/red pill; see
  `docs/assets/readme/volume-mixer.png`) when `isMuted && micMuteMenuBarIndicator`. The menu bar icon also
  reappears for this indicator even if the user hid it (CHANGELOG 471).
- **Feedback on toggle** (`MicMuteService.finish`, :~290): a floating HUD: icon `mic.slash.fill` + **"Microphone muted"**,
  `mic.fill` + **"Mute off"**. If any microphone could not be reached: warning HUD **"Some microphones could not be
  muted"** / **"Some microphones are still muted"**. If the Dynamic Island shows microphone notices, it shows there
  instead of the HUD (macOS-specific). Mascot reaction skip.

Keys:
| Key | Type | Default | Meaning |
|---|---|---|---|
| `micMuteShortcutEnabled` | Bool | false | Registers the global shortcut |
| `micMuteShortcut` | String | Ctrl+Opt+Cmd+M | Shortcut (hotkey id 12) |
| `micMuteMenuBarIndicator` | Bool | **true** (registered default; "owner's call", Defaults:1794) | Badge on status icon while muted |
| `micMuteActive` | Bool | false | Muted state, **survives relaunch** |
| `micMuteSavedVolume` | Double | 0.75 | legacy fallback level to restore |
| `micMuteSavedVolumes` | `[uid: Double]` | absent | Levels to restore per device |
| `micMuteSavedChannelVolumes` | `[uid: [channel: Double]]` | absent | Per-channel levels (balance preserved) |
| `micMuteMutedDevices` | `[uid]` | absent | UIDs of devices this app silenced ("claims") |
| `panelUtilityMicMute` | Bool | true | Show Quick toggle tile |

### 4.2 Mute-all semantics (`V/Services/QuickTools/MicMuteService.swift`, `MicMuteSupport.swift`)
- Mutes **every input-capable device**, not just the default (an app may be pointed at a headset while the default
  is muted). The app's own private aggregates are skipped by name.
- Per device: use its **hardware mute switch** if it has one; else set **input volume to 0** (all channels, main and
  per-channel), saving the previous level(s). A device is "claimed" (recorded in `micMuteMutedDevices`) only if it
  actually went silent (volume write accepted *and* read back <= 0.01). A device already silent when muting
  (user-muted) is left alone and **not** claimed, so unmuting never opens something this app did not close.
- Unmute restores **only claimed devices** present now: clear mute switch, or restore saved volume (per-channel
  levels, balance preserved). Restore level fallback chain: saved per-device (>0.01) -> legacy 0.75 key if >0.01 ->
  **0.75** (`volumeToRestore`). A level <= 0.01 is never saved (so unmute can't restore silence).
  If the claim record is *missing* (never tracked/settings moved) -> restore every present device; if it is an *empty
  list* -> restore nothing.
- Devices unplugged while muted keep their claim and get their level back when they return. Devices that appear while
  muted are muted immediately. Mute is **re-asserted** on device-list or default-input change (listeners only live
  while a mute or outstanding claim exists).
- Disabling the feature (or app teardown/quit) **unmutes** so a mic is never stranded.
- Partial failure: device that has no mute/level controls but is actively recorded ("running somewhere") counts as
  failed -> partial HUD. An aggregate device or an idle device with no controls does NOT make a result partial
  (`MixerInputVolumeTests` 716-770).
- Input-level slider is disabled/unadjustable while muted; adjusting level while muted cannot reopen the mic (muting
  serializes after queued gain writes; a failed mute does not permanently disable gain control) (tests 575-635).

### 4.3 Preferred input device + input level (mixer panel)
- **Preferred microphone** (`preferredInputDevice` UID; unset = "Default" i.e. follow system). Rule
  (`resolveInputDevice`, MixerRoutingSupport:840):
  - no preference -> follow current system input;
  - preferred present and != current -> **set it as the system default input** (re-applied whenever the device list or
    default changes); present and already current -> no write;
  - preferred missing -> effective stays current system input, flag `preferredUnavailable` -> picker keeps the saved
    UID with row **"Microphone unavailable"** and a message **"Using default until this microphone returns."**;
    the preference is **not deleted**.
  - The first override remembers the original system input; **on quit/feature off the original is restored**, but only
    if the app is still the last to have set it (system input still equals what the app applied) and the original
    device still exists (`restorableInputDeviceUID`, tests 786-802).
- **When Audio priority input is enabled**, preferred input is dormant: the picker shows/sets the *current* input
  directly (selecting writes the system default, persists across quit, supersedes any restore record) and the
  saved preferred UID is left untouched so it resumes if priority is turned off
  (`selectedInputDeviceUID`, tests 521-536). If the mixer is uninstalled, the saved preferred is not applied.
- **Input level**: slider 0-100 % on the effective input device when it has a settable volume (virtual master with
  per-channel fallback; multiple streams all follow the slider; zero channels = no control). Writes are clamped to
  [0,1], non-finite ignored, a late/stale write for a replaced device or recycled object is dropped, newest drag wins
  (`MixerInputVolumeTests`).

---

## 5. `audioPriority`: Audio device priority (output + input)

### 5.1 What the user sees
- Disclosure titled **"Audio priority"** (chevron + `list.number` icon) inside the mixer's Options (panel), or a
  standalone panel section "Audio priority" when the mixer is not installed, or a Settings card.
  Caption: **"Devices are selected in priority order. When a higher-priority device connects, it becomes active. When
  the active one disconnects, the next available takes over."**
- Two subsections separated by a divider, each with a header (icon + title + mini switch):
  - **"Output priority"** (speaker icon), switch tooltip/label **"Automatically switch to the highest-priority output"**.
  - **"Microphone priority"** (mic icon), switch **"Automatically switch to the highest-priority microphone"**.
- Each list is a **complete ordered list** of known devices (not only connected). Row: rank number (1-based), device name
  (middle-truncated; secondary color if offline), `Current` badge (accent color) on the active device and an accent
  outline/8 % tint; offline rows show **"Unavailable"** in orange under the name (stored last-known name is displayed);
  a `line.3.horizontal` **drag handle** on the right; reorder by drag and drop; VoiceOver actions **"Move up"/"Move down"**.
  Empty-list text: "No outputs found" / "No microphones found".

### 5.2 Keys
| Key | Type | Default | Meaning |
|---|---|---|---|
| `audioPriorityOutputEnabled` | Bool | **true** (registered) | Auto-switching of output. Feature itself is not installed by default, so on install both halves are on; an explicit off persists |
| `audioPriorityInputEnabled` | Bool | **true** | Same for mic |
| `audioPriorityOutputUIDs` | `[String]` | `[]` (removed when empty) | Ordered UIDs, deduped, max **64** (`audioPriorityMaxListSize`, Defaults:2657) |
| `audioPriorityInputUIDs` | `[String]` | `[]` | Same |
| `audioPriorityDeviceNames` | `[uid: name]` | `{}` | Last-known names, pruned to UIDs in a list |

Backup: all three are registered keys exported with settings once.

### 5.3 Behaviour
- **Trigger**: only an *availability change* (a UID entering/leaving the eligible set) or the user editing the list /
  enabling the switch. A change of only the default device (e.g. user picks manually) does NOT re-enforce
  (`deviceAvailabilityChanged`, test "changing only the default device does not count as a connection event"). So a
  manual selection stays until hardware changes or priority is edited.
- First observed device set is a baseline (no enforcement at launch from the empty initial publication).
- Events are debounced **0.25 s** (`eventEnforcementDelay`) to coalesce connect/disconnect bursts; intermediate
  incomplete inventories are ignored.
- **Enforcement**: target = first UID in the list that is currently available (eligible outputs: can be default
  output; inputs: all input devices); duplicates/invalid skipped. None available -> leave system choice alone.
  Write only if target != current. Output switch via `setPriorityOutputDeviceUID` (does **not** wipe per-app
  routes); input via `setCurrentInputDeviceUID` (persists, supersedes preferred-input restore).
- **List maintenance** (`mergeAvailableDevicesIntoPriorityLists`): empty list is seeded
  (`initialPriorityList`): current device first, then **built-in**, then **other hardware**, then **virtual/aggregate**;
  within a tier the available order is kept. A device the list has never seen waits **2 s** (`newDevicePlacementDelay`)
  for the OS to settle, then is placed (`placingNewPriorityDevice`): **first if it is the current device** (so headphones
  the OS just switched to are not taken back), else above the first virtual entry (or last if it is virtual itself).
  Already-ranked devices keep their place. While a new device is "unplaced" and is the current one, enforcement is
  skipped. Tier from transport type: built-in -> builtIn; virtual/aggregate/auto-aggregate -> virtual; everything else -> hardware.
- Disconnected devices keep their position (offline), reconnect re-promotes them automatically.
- Disabling the feature sets both enable flags false in memory and tells the input manager priority is inactive;
  the shared device observers keep running only if mixer/switcher need them.
- Independent of mixer: no extra permissions (`permissions.isEmpty`), group sound.
- Tests: `T/AudioPriorityTests.swift` (all of the above; see "priority falls through unavailable devices in the saved
  order", "a virtual device in use still leads a new list, so installing changes nothing", etc.).

---

## 6. `musicBlock` (skip on Linux)
"Music app blocker": prevents Music/iTunes from launching after a detected media key (Accessibility). Strings
(for reference only): "Stop Music from opening on its own", "Blocks the music app opening after a detected media key.
Requires Accessibility access. Headphone commands without a detected key are left alone."

---

## 7. Feature catalog metadata
| Vorssaint id | Hub title (enUS) | Hub description | Installed by default | Permissions | enabledKeys |
|---|---|---|---|---|---|
| `mixer` | "Volume mixer" (`mixerSection`) | "Per-app volume, pinning and custom order" | yes | audioCapture, accessibility | none |
| `soundOutputSwitcher` | "Output switcher" | "Cycle sound outputs with a shortcut" | yes | none (`audioPriority` and switcher: no extra permission) | `soundOutputSwitcherEnabled` |
| `audioPriority` | "Audio device priority" | "Automatically use your preferred audio devices" | **no** | none | output+input enable keys |
| `micMute` | "Mute microphone" | "Mute the microphone from anywhere" | yes | none | none (shortcut separate) |
| `musicBlock` | "Music app blocker" | "Block music launches from detected media keys" | yes | accessibility | `musicBlockEnabled` |

Group name: "Sound" (`groupSound`). Feature icons (SF Symbols): mixer `speaker.wave.2`, soundOutputSwitcher
`hifispeaker`, audioPriority `list.number`, micMute `mic.slash`, musicBlock `music.note`
(`V/Core/FeatureCatalog.swift:163-167`). Runtime wiring: `V/App/FeatureRuntime.swift:293-311`. The shared
device-observation substrate starts if mixer OR audioPriority OR soundOutputSwitcher is installed; per-app process
monitoring only if mixer (`MixerRoutingSupport.observationNeeds`, line 14).

---

## 8. Reusable English strings (collected)
Mixer: "Volume mixer", "Apps that use audio show up here", "Reset to 100%", "Default", "current", "Output unavailable",
"Using default until this device returns.", "This app manages its own audio.", "Choose output",
"Output", "No outputs found", "Choose system output", "Could not switch: %@", "System sounds",
"Choose where alerts and sound effects play", "Microphone", "No microphones found", "Microphone unavailable",
"Using default until this microphone returns.", "Choose microphone", "Apps in the list", "All", "Hidden", "Hide from the list",
"Hide inactive apps", "Pin to Top", "Unpin", "Move Up", "Move Down", "Hold Command and drag to reorder" (Linux: use
a different gesture, e.g. "Drag to reorder"), "Actions", "Options".
Headphone guard: "Lower volume when headphones disconnect", "Adjusts output when wired or Bluetooth headphones
disconnect.", "Volume after disconnect". Finer steps: "Use finer volume steps",
"Turns volume wheels and keys into smaller system volume steps.", "Could not listen for volume keys."
Switcher: "Output switcher", "Switch outputs with shortcut", "Choose outputs and use the shortcut to move to the next
available one.", "Outputs in cycle", "Select at least one available output.", "Global shortcut",
"macOS rejected this shortcut. Choose another one." (replace "macOS" with "The system").
Priority: "Audio priority", "Output priority", "Microphone priority", "Automatically switch to the highest-priority output",
"Automatically switch to the highest-priority microphone", "Move up", "Move down", "Unavailable", "Current",
"Devices are selected in priority order. When a higher-priority device connects, it becomes active. When the active one
disconnects, the next available takes over."
Mic mute: "Mute microphone", "Unmute microphone", "Cuts the Mac’s microphone with a click or shortcut, across every app."
(Ubikit: "...your microphone..."), "Microphone muted", "Mute off", "Some microphones could not be muted", "Some microphones
are still muted", "Show in the menu bar while muted", "A red crossed-out mic appears beside the app’s icon in the menu
bar while this feature mutes it."
README bullets: "Set volume per app, boost quiet audio past 100%, and pin or reorder favorites. No audio driver required.",
"Play music through speakers while a call uses your headset.", "Switch audio outputs with a shortcut and lower the volume
when headphones disconnect.", "Choose a preferred input, adjust its level on supported devices, and mute all
microphones with one shortcut."

---

## 9. Edge-case checklist for a Linux port (derived from the tests)
1. Volume 0..200 % per app; system and mic 0..100 %. Typed percent clamps, accepts "%" and surrounding whitespace.
2. Unity values are not stored (saves cleanly, "untouched" semantics = do not touch the stream when 100 % and no route).
3. Key by app id (desktop-file/app id; fallback to process name); same-named processes share the saved volume; unnamed = session only.
4. Boost > 100 % needs peak limiting or at least a clearly marked boost range (amber + bolt) and a ceiling at 200 %.
5. Never hide an app that has a custom volume/route when "hide inactive" is on.
6. Hidden apps are never modified.
7. Saved routes to missing devices are retained (not deleted) and surface as "Output unavailable" + fallback message.
8. Manual system-output change and output-switcher shortcut: clear all per-app routes, keep volumes. Priority switch: keep routes.
9. Switcher: cycles in *selection order*, wraps, skips unavailable, falls to first if current not in cycle, no-op success if the only
   selected is current, failure message if none available.
10. Priority: baseline snapshot at start, trigger only on connect/disconnect or list edits; 0.25 s debounce; 2 s settle for
    new devices; place current device first, otherwise above virtual; seed order current > builtin > hardware > virtual.
11. Headphone guard: lower only on headphone -> non-headphone default transition, clamp 10-100 default 25 step 5; restore
    only if volume still equals the lowered value; reset the guard when headphones return.
12. Mic mute: all inputs, claim only what you silenced, restore only claims, fallback level 0.75, re-assert on device
    change, persists across relaunch (`micMuteActive`), release on feature off/quit, partial-failure notice.
13. Preferred mic: dormant while input priority is on; restore original input on quit only if unchanged since.
14. Percent field: Esc cancels, Return/blur commits, invalid input cancels with a beep, IME composition keeps Esc.

## 10. Linux mapping notes (suggestions, not from source)
- Per-app volume/routing: PipeWire per-stream (`sink-input`) volume and `target.object`/`pw-metadata` move; no tap or
  limiter needed for <=100 %; list streams grouped by owning app (`application.process.binary`, `application.id`,
  `pipewire.access.portal.app_id`, desktop entry for icon). Playing-dot = stream state `running` (not corked).
- Default output/input: WirePlumber `default.audio.sink|source` metadata (or `pactl set-default-sink`). "System sounds"
  picker has no direct analogue (event sounds follow the default sink); likely omit.
- Headphone detection: use port type/`device.form-factor` where available; keep name heuristic as fallback.
- Mic mute: `pactl set-source-mute` for every source (skip monitors); no per-channel gain fallback is needed when the
  mute switch exists; still keep the claim/restore logic for user-muted sources.
- Priority/auto-switch: WirePlumber already has priority-based default selection; implementing Ubikit's own list means
  setting the default via metadata on device add/remove events and ignoring pure default-change events.

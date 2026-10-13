# Vorssaint System Monitor: behavioral spec for Ubikit Phase 2

Source: `/home/furkan/claude-projects-new/vorssaint-ref`. Path prefixes: `V/` = `Sources/Vorssaint/`, `T/` = `Tests/`.
Line numbers refer to those files. Strings quoted are `enUS` ones (`V/Core/Localization.swift` ~2478-2500 and
~3105-3245; `V/Core/FeatureStrings.swift:2723-2756` for alerts). Vorssaint ids to Ubikit ids:
`monitorCPU`->`monitor_cpu`, `monitorGPU`->`monitor_gpu`, `monitorMemory`->`monitor_memory`,
`monitorNetwork`->`monitor_network`, `monitorDisk`->`monitor_disk`, `monitorPower`->`monitor_power`,
`connectedDevices`->`connected_devices`, `fanControl`->`fan_control` (phase 9).

## 0. Headline findings (read first)

1. **`connectedDevices` is NOT Bluetooth batteries.** In Vorssaint it is a **count + list of external USB peripherals**
   (`V/Services/Metrics/USBDeviceSampler.swift`, strings "Connected Devices" / "1 device connected" / "%d devices
   connected" / menu bar label "USB"). Bluetooth/HID accessory batteries are the separate **"Peripheral battery"**
   reading and live inside `monitorPower` (`menuBarPeripheralBattery`, rows in the Power card, `PeripheralBatterySampler`).
   Ubikit's catalog blurb for `connected_devices` ("Battery levels of Bluetooth mice, keyboards and headphones",
   `crates/ubikit-core/src/catalog.rs:1111`) conflates the two. **Decision needed from the controller** (section 11):
   recommended = `connected_devices` implements Vorssaint's USB device count/list and **also** hosts the Bluetooth
   battery list (so the Ubikit blurb stays true); `monitor_power` keeps only the system battery. Both facts are spec'd below.
2. **There is no history-length or sample-interval-per-graph option.** Graph history is a fixed ring of **120 samples**
   (`V/Services/SystemMonitor/SystemMonitor.swift:208`); the only cadence setting is the global
   `monitorIntervalSeconds` in {1, 2, 5} (default 2). At the default that is 4 minutes of history. "Graph scale
   options" = exactly one boolean, `monitorGraphScale` ("Show graph scale"), plus seven per-graph on/off switches.
3. **Memory pressure** is the kernel's `kern.memorystatus_vm_pressure_level` (1 normal, 2 warning, 4 critical) shown as a
   traffic-light pill, not a computed percentage. On Linux use PSI (`/proc/pressure/memory`), see section 9.
4. **"Charge time"**: Vorssaint shows only **time remaining while discharging** ("Battery time remaining", system
   estimate, format `3h 5m`). It never shows time-to-full. Showing time-to-full on Linux would be a deliberate extension.
5. **Energy-hungry apps** ("Apps using significant energy") is not a real energy-impact metric: it is
   `CPU share + GPU share` per app, rows with sum >= 2 %, top 15 (`ProcessUsageService.topEnergy`, lines 228-278).
6. **Alerts**: six alerts, all off by default, one shared "repeat the same alert after" cooldown (2/5/15/30/60 min,
   default 15), CPU load and both temperature alerts require the reading to hold **>= 12 s across distinct samples**
   (`SustainedAlertGate`). Memory/disk/battery alerts fire on a single reading (cooldown only).
7. Fan control is out of scope here; relation in section 10.

---

## 1. Shared architecture and sampling rules

### 1.1 Demand-driven sampler (`SystemMonitor`, V/Services/SystemMonitor/SystemMonitor.swift)
- One singleton timer; **zero idle cost**: the timer runs only if some consumer exists (`shouldRun`, line 467): a full
  monitor surface (Settings page, depth counter), the open menu panel (reports exactly which cards are visible via
  `SystemMonitorPanelNeeds`, lines 88-128), the Dynamic Island, a pinned menu-bar metric, or an enabled alert.
- A **sampling plan** (`currentPlan`, lines 517-607) decides which metric families are read: panel needs (card visible
  AND its per-item toggle on), menu bar pins, alerts. A metric family whose hub feature is uninstalled
  (`monitorCPU`... ) is never sampled even if pinned/alerting (lines 581-605); temperatures ride with their parent
  (CPU temp with `monitorCPU`, GPU temp with `monitorGPU`, battery temp with `monitorPower`).
- **Per-core data** is read only while the System card is visible AND CPU row on AND "Per core" on (line 543-545);
  a CPU pinned to the menu bar or watched by an alert never reads every core.
- A settings change that alters the plan triggers an immediate resample (`resyncIfPlanChanged`, lines 416-423) rather
  than waiting up to 60 s.
- Only one refresh in flight; extra requests coalesce (`refreshInFlight/pendingRefresh`, lines 691-695). If every
  needed metric was stride-skipped the publish is skipped (lines 931-940).
- Timer tolerance 15 % of the cadence (line 666). Timer cadence = GCD of the needed strides (`MonitorSamplingPolicy.wakeTicks`).

### 1.2 Sample intervals (`MonitorSamplingPolicy`, V/Services/Metrics/MonitorSamplingPolicy.swift:75-108)
User interval `I` in {1,2,5} s. A kind samples every `ceil(target / I)` ticks.

| Metric kind | Foreground (panel/island/Settings open) | Background (menu bar / alerts only) |
|---|---|---|
| cpu, memory, network, power draw (watts pinned to bar) | every tick (1 s target -> `I`) | 1 s target -> every tick |
| disk | 1 s | 10 s (must stay < DiskSampler.maxGap 15 s) |
| power (charge %, time, health) | 1 s | 15 s |
| temperature (cpu/gpu/battery) | 1 s | 15 s |
| gpu usage | 1 s | 10 s |
| fan speed | 1 s | 5 s |
| connected devices (USB) | 2 s | 10 s |
| peripheral battery | 15 s | 60 s |

Extra rules: GPU is **not** read on the tick that opens the panel, and a deferred GPU read follows 0.9 s later, so the
popover animation is not mistaken for load (lines 361-373, 453-460, 822-841). A system power-source notification
(plug/unplug, new time estimate) triggers an immediate refresh when power is needed (lines 248-262).

### 1.3 Carry-over / smoothing (what the UI sees)
- CPU %: if one read fails the previous value is carried for up to 3 missed samples then dropped (lines 733-752). A gap
  > 12.5 s between two reads (sleep, CPU not needed) yields no value: the old ticks become only a baseline (line 1129).
- GPU %: `stabilizedGPUUsage` (`V/Services/Metrics/MetricFormat.swift:413-421`): value clamped 0..1; if rising, the new
  displayed value is `min(raw, prev + 0.20)`; if falling `prev*0.35 + raw*0.65`; first sample = raw. Missing reads
  carried 3 samples then nil.
- Temperatures (`TemperatureSensorSelector.stabilizedTemperature`, TemperatureSensorSelector.swift:135-150): a reading
  is valid if `> 1`, `< 125` (CPU/GPU also `>= 10`); an invalid/missing read reuses the cached value for <= 4 misses and
  <= `max(12 s, 2.2 * temperature stride)`; then nil ("-"). The cached value keeps its real read timestamp so a
  carried value can never age into an alert.
- Memory: if the reading fails, hold the previous reading for <= 4 misses / 12 s (lines 953-992); pressure keeps the
  last known level when the new one is unknown.
- Fan, disk, power, USB: last reading is carried between strides.
- **History** (`MetricHistory`, MetricFormat.swift:514-535): ring of 120 values, oldest->newest, pushed only on a fresh
  sample; published to the UI only while a graph surface is visible (empty otherwise, ring is retained). Graph needs
  `>= 2` points to draw. Histories: cpu (0..1), gpu (0..1), memory used (0..1), memory app (0..1), net down/up (B/s),
  disk read/write (B/s, summed over unique physical disks), system power (W), battery charge (0..1).

### 1.4 Number formatting (MetricFormat.swift; pinned by T/MetricsFeatureTests.swift:1-140)
Decimal separator follows the user's region, not the app language (`MetricFormat.locale`).
- **Bytes (memory, session totals, byte rates): base 1024**, units `B KB MB GB TB PB`; "one decimal under 10, none
  at/above" (`1.5 KB`, `10 KB`, `954 MB` for 1e9). Promotion happens on the *rounded* number: 1023.6 B/s -> `1.0 KB/s`,
  1,048,575 B -> `1.0 MB` (never "1,024 KB").
- **Disk sizes: base 1000** ("Finder style"): `245 GB`, `1.0 TB`; `diskBytesPrecise` uses 2 decimals for TB/PB (`14.88 TB`).
- **Compact rate (menu bar)** `bytesPerSecCompact`: `0B`, `320K`, `1.2M`, `1022B`, `1023.6->1.0K`, `9.96K->10K`; at most 5 chars.
- **Bits mode** (setting `networkSpeedUnit` = `bits`): `bitsPerSec` uses base 1000, units `bps Kbps Mbps Gbps`:
  `1500 B/s -> "12 Kbps"`, `1.2e6 B/s -> "9.6 Mbps"`, `125e6 -> "1.0 Gbps"`, non-finite -> `0 bps`. Compact: `800b`,
  `320Kb`, `9.6Mb`, `10Mb`, `8.0Gb`; never wider than 5 chars. Only an explicit `"bits"` value selects bits.
- Percent: `Int(round(clamp(f,0,1)*100)) + "%"`. Watts: `8.5 W` under 10, `23 W` above; compact `9W`.
- Temperature stored in C; display `"%.0f °C"` / `"%.0f °F"` (`celsius*9/5+32`); compact `"%.0f°"`; menu bar label suffix `°C`/`°F`.
- Uptime (`MetricFormat.uptime`): `>=1 d: "3d 4h"`, `>=1 h: "5h 12min"`, else `"7min"`.
- Graph ceiling (`graphCeiling`, line 326): peak rounded **up** to 1,2,5,10,20,50,100,200,500 x `unitStep^k`
  (`unitStep` 1024 for byte rates, 1000 for watts). Examples (tests): 1.3 MB/s -> 2 MB/s; 600 KB/s -> 1 MB/s;
  12.4 W -> 20 W; 20 W stays 20 W. Network graph in bits rounds in bits, plots in bytes (`2000 B/s -> 2500 B/s`, label
  `20 Kbps`; bytes `1500 -> 2048`, label `2.0 KB/s`). CPU/GPU/memory/battery graphs use fixed ceiling 100 %.

---

## 2. The "System" panel tab layout

Vorssaint's menu panel is a stack of **sections** (`PanelSectionID`, V/UI/MenuPanel/PanelLayout.swift:12-114), navigated
by an icon-only tab bar (one section at a time). Monitor sections, canonical order: `system`, `network`, `disk`, `power`
(then `fanControl`). Section visible = `monitorShowSystem/Network/Disk/Power` (all default true) AND at least one of its
gating features available (`featureGate`: system = CPU|GPU|Memory|ConnectedDevices; network; disk; power). Section order
and per-card block order are user-reorderable (edit mode shows drag handles + an eye/hide button on every item; hidden items
show as a "Hidden" row to restore); keys `panelSectionOrder`, `panelSystemOrder`, `panelNetworkOrder`, `panelDiskOrder`,
`panelPowerOrder` (comma-joined ids; absent = canonical). A "reset" action restores order and sets every item toggle true.
Ubikit's catalog folds these into one `system` tab (`panel_tab: system`), so treat them as stacked cards in that tab.

### 2.1 System card (`SystemSection.swift`), blocks in default order, a `Divider` between rendered blocks
1. **temps** ("Temperatures"): two equal tiles side by side, `CPU` and `GPU` (icon + label 10 pt, value 15 pt semibold
   rounded, e.g. `67 °C`, `-` when unavailable). CPU tile only if `monitorCPU` available, GPU tile only if `monitorGPU`.
   If both are nil show "Sensors unavailable on this Mac". Toggle `monitorSysTemps`.
2. **usage** ("Hardware usage" label + "Open Activity Monitor" icon button): rows of
   `[chevron] [label 52 pt] [thin capsule bar] [NN% right-aligned 38 pt]` for CPU then GPU; bar tint accent <60 %,
   yellow 60-85 %, red >= 85 %. Under each row, if its graph toggle is on and history has >= 2 points, a 30 pt tall
   filled sparkline (CPU accent colour, GPU cyan) with zero baseline and, if `monitorGraphScale`, a dashed top rule labelled
   `100%` over the oldest samples. Clicking a row expands a **per-app breakdown** (top 15 apps; `breakdownMeasuring` =
   "Measuring..." while the first delta is pending). CPU expansion, when "Per core" is on, first shows the **core
   matrix**, then a collapsible "Apps using CPU" list (default expanded). Toggles `monitorSysCPU`, `monitorSysCPUCores`,
   `monitorSysGPU`, `monitorGraphCPU`, `monitorGraphGPU`.
3. **memory** ("Memory"): header row `[chevron] Pressure [traffic-light pill: Normal/Caution/Critical] ... "used / total"`
   (value follows `monitorMemoryMetric`); then indented secondary rows `Compressed`, `Cached files`, `Swap used`
   (each only if known); then graph (mint, ceiling 100 %); click row = top memory apps (RSS/footprint, bytes). Toggle
   `monitorSysMemory`, `monitorGraphMemory`.
4. (alerts block exists in code but is filtered out of the panel; alert rules are configured in Settings only, line 123-128.)
5. **uptime**: clock icon + "Up for 3d 4h". Toggle `monitorSysUptime`.
6. **connectedDevices**: row `Connected Devices .... N >` (cable icon); click opens the device detail list.
   Toggle `monitorSysConnectedDevices`.

### 2.2 Network card (`NetworkSection.swift`), blocks: speed, apps, totals, addresses, test
- **speed**: two columns `down-arrow Download <rate>` and `up-arrow Upload <rate>` (13.5 pt semibold rounded; shows
  "Measuring..." until the second counter sample) + a small `B/s` / `bit/s` toggle button that flips
  `networkSpeedUnit` for the whole app (tooltip "Network speed unit"); beneath, a 30 pt graph with download filled
  (accent) and upload as a line (green), **sharing one scale**, ceiling label = `networkRate(ceiling)`. Toggles
  `monitorNetSpeed`, `monitorGraphNetwork`.
- **apps** ("Apps using network"): top 6 apps, row value `down-arrow<compact> up-arrow<compact>`; empty state "No apps using
  network now". Sampler runs only while this block is visible (12 s lease, 5 s sample interval; `nettop`). Toggle `monitorNetApps`.
- **totals**: `This session` ... `down-arrow 1.2 GB  up-arrow 340 MB` (session = since the app started watching, not since boot). `monitorNetTotals`.
- **addresses**: label `Local IPv4`, right-aligned multi-line list of `192.168.0.19 (Wi-Fi)`, selectable text; blank if none.
  Only IPv4, interface must be UP and RUNNING and pass the same interface filter (no loopback/VPN/bridge). Read from
  local interface list only; sorted lexicographically. `monitorNetAddresses`.
- **test**: button `Speed test` (after a result: `Test again`; while running spinner + "Testing..."), right side
  `down-arrow 93.4 up-arrow 41.2 Mbps` (1 decimal below 100, 0 decimals at/above), caption `Latency: 12 ms`, or orange
  "Test failed". `monitorNetTest`.

### 2.3 Disk card (`DiskSection.swift`), blocks: usage, activity, smart, protection, tools
- A **disk selector** grid (adaptive 96-138 pt buttons, icon internal/external, name, `NN% used`; eject glyph on ejectable
  externals) chooses which volume the blocks below describe; first (internal root) is selected by default; "Select disk"
  label. Empty: "No mounted disks found."
- **usage** ("Disk usage"): title row (icon, name, tags `APFS`/fs label + `Internal|External`), 6 pt bar (accent <75 %,
  yellow <90 %, red >=90 %), `NN% used ... X GB available`, `used / total`, and (if >= 500 MB) `N GB purgeable`.
- **activity** ("Live activity"): `Read` (accent) and `Write` (pink) columns in `bytesPerSec`, graph (ceiling by
  `graphCeiling(unitStep: 1024)`, label `bytesPerSec(peak)`), and `This session down-arrow <read total> up-arrow <written total>` (decimal sizes).
- **smart** ("SMART"): Status, Total written, Total read, Temperature, Health %, Power cycles, Power on hours (only the ones known);
  else "SMART unavailable for this disk". **protection** ("External protection"): `Eject` / `Eject all` buttons +
  caption ("Eject before unplugging." / "No external disk ready to eject."). **tools** ("Tools"): `Open` volume in file manager, `Storage` settings.
  Toggles `monitorDiskUsage/Activity/SMART/Protection/Tools`, `monitorGraphDisk`.

### 2.4 Power card (`PowerSection.swift`), blocks: charge, temperature, system, adapter, battery, remaining, health, peripherals
Rows are hidden individually when the hardware gives no value; if nothing is shown the card says "Power metrics
unavailable on this Mac". Battery-specific blocks only exist when an internal battery is present.
- **charge**: `[bolt|battery icon] Battery [bar tinted red <20 %, yellow <40 %, green] NN%`, optional 30 pt graph of charge
  history (green, ceiling 100 %), and a collapsible **"Apps using significant energy"** list (top 15, value `x.y%`;
  empty text "No significant energy use"; "Measuring..." while loading). Icon = bolt when charging OR external power connected.
- **temperature** ("Battery temperature"), **system** (bolt "System" `12 W` + power graph, ceiling `graphCeiling(unitStep:1000)`),
  **adapter** ("Adapter" watts, caption "30 W max" or "Plugged in", shown only on external power with a reading),
  **battery** ("Battery" `abs(flow)` watts, caption "Charging" if flow >= 0 else "On battery"),
  **remaining** ("Battery time remaining", `3h 5m`, caption "System estimate", or `...` + "Calculating..."; shown only when on
  battery and not charging), **health** ("Battery health" `NN%`, caption `N cycles`), **peripherals** ("Peripheral battery":
  up to 5 devices, sorted lowest charge first, `name ... NN%`, `+N` for extras; only shown if `menuBarPeripheralBattery` is on).
  Toggles `monitorSysBattery`, `monitorPwrTemperature`, `monitorPwrSystem/Adapter/Battery/TimeRemaining/Health`,
  graphs `monitorGraphPower`, `monitorGraphBattery`.

### 2.5 Metric detail view (`MetricDetailView.swift`)
Clicking a menu-bar metric (or an island tile) opens the panel (or island page) focused on a **detail view** for that
metric family: a summary card (icon, big 28 pt primary value, 10.5 pt secondary value, history graph 38 pt tall), a detail
card of label/value rows, the speed-test card (network), and a process card (per-app list) for CPU/GPU/memory/power/network.
`MenuBarMetric.detailKind` maps pins to detail kinds (cpu, gpu, memory, network, disk, battery, power, fan, connectedDevices;
V/UI/MenuPanel/MetricDetailView.swift:7-118). Rows per kind (lines 372-490): CPU = Usage, Temperatures, Uptime; Memory =
used/total, Pressure, Compressed, Cached files, Swap used; Network = Download, Upload, This session; Disk = name used %, Available,
Purgeable, Read, Write; Battery = Charge, Battery flow, Temperature, Health, Cycles, Peripheral battery; Power = System,
Adapter, Battery, time remaining; Connected devices = one row per device (name, vendor) or "No external devices connected".

### 2.6 CPU per-core matrix (`CPUCoreMatrix.swift`, `CPUCoreSampler.swift:82-157`)
One 60 pt tall vertical bar per **logical core**, fill height = utilization (`busy/total`, nil shown as dashed "-"),
grouped by core class with a caption `"<Class> x<count>"` (Apple: Super/Performance/Efficiency, widths weighted
1.5/1.25/1.0; unknown/mismatched topology collapses to one group named "CPU"). Bars 14 pt wide + 4 pt gap, groups 12 pt
apart, wrapped to the available width (max 12 bars per chunk, balanced chunking). Accessibility label `Core %d`, value percent;
title "Logical CPU cores"; hint "Each bar is one logical core. Its fill height shows utilization, not remaining performance."
Per-core usage = (user+system+nice)/(all ticks) delta; wrap-safe for 32-bit counters; unchanged counters => nil, not 0.

---

## 3. Feature-by-feature behavior

### 3.1 CPU (`monitorCPU`): usage, temperature, per-core, process list
- **CPU % definition** (`readCPUUsage`, lines 1106-1137): `(user+system+nice) / (user+system+idle+nice)` ticks since the previous
  read, whole-machine average (0..1). First read after start/gap only sets baseline (tests: `T/SystemMonitorCPUTests.swift`).
- **Temperature**: hottest **core** sensor wins (SMC Tp*/Te*); if no mapped core sensor answers, hottest CPU-family sensor
  (`displayedCPUTemperature`, TemperatureSensorSelector.swift:86-102); readings outside `[10,125)` C ignored. No averaging.
- **Process list** (`topCPU`, ProcessUsageService.swift:403-487): cumulative CPU ns per pid from libproc, delta over the
  wall-clock interval, `pct = dNs / (elapsed * 1e9 * activeProcessorCount) * 100` (share of the *whole machine*, 0-100), rows < 0.01 % dropped, then
  **consolidated under the responsible app** (helpers fold into their app), then **scaled down** if the sum exceeds the aggregate
  CPU % (`processReconciliationScale = min(1, aggregate/sampledTotal)`, never up). Refresh = monitor interval; baseline
  re-primes if the previous sample is > max(30, 4*interval) s old. Value displayed `%.1f%%`.
- Settings keys: `monitorSysCPU`, `monitorSysCPUCores` ("Per core"), `monitorGraphCPU`, `menuBarCPU`, `menuBarCPUTemperature`,
  `monitorAlertCPU(+Threshold)`, `monitorAlertCPUTemperature(+Threshold)`.

### 3.2 GPU (`monitorGPU`)
- Usage = IOAccelerator `PerformanceStatistics["Device Utilization %"]` / 100 (first accelerator that reports it), smoothed as in 1.3.
  Temperature = max of SMC `Tg*` keys in `(1,125)`.
- Panel: usage row + graph (`monitorGraphGPU`) + per-app GPU list (GPU ns per pid from IOAccelerator user clients,
  `percent = dGPUns/elapsedNs*100`, >= 0.05 % kept, capped 100, same consolidation/reconciliation as CPU).
- Keys: `monitorSysGPU`, `monitorGraphGPU`, `menuBarGPU`, `menuBarGPUTemperature`. No alert for GPU.

### 3.3 Memory (`monitorMemory`): usage, pressure, swap
- **Used (default metric "Memory Used")** = App memory + wired + compressed (+ tagged-memory storage), clamped to total
  (`MetricFormat.memoryUsed`, lines 79-99). **App memory** = (internal pages - purgeable pages) x page size. **Compressed** = compressor
  pages x page size. **Cached files** = file-backed (external) pages x page size (not counted in Used). **Swap used** =
  `vm.swapusage.used`. User choice `monitorMemoryMetric` = `used` | `app` ("Measure memory as": "Memory Used" / "App Memory") drives the
  panel "used / total" text, the % in the menu bar, the graph (`memoryHistory` vs `memoryAppHistory`) and the bar.
  Unknown value falls back to `used`.
- **Pressure**: kernel level 1/2/4 -> Normal / Caution / Critical (pill green/yellow/red; unknown shows "-" grey). No percentage. No hysteresis in the monitor itself.
- Display: bytes via `ByteCountFormatter(.memory)` ("7.2 GB" style, base 1024) in the panel; menu bar shows percent `Int(round(used/total*100))%`, placeholder `--%` when unavailable.
- Menu bar style (`menuBarMemoryStyle`): `percent` (default) | `dot` (pressure dot only) | `both`; in Settings the memory tile has a "Pressure dot" option (percent<->both).
- Keys: `monitorSysMemory`, `monitorGraphMemory`, `monitorMemoryMetric`, `menuBarMemory`, `menuBarMemoryStyle`, `monitorAlertMemory`.
- Process list (`topMemory`): `ps -m` ranking then kernel **physical footprint** per pid (not RSS, which over-reports; issue #174), consolidated by app, cached 8 s; value in bytes.

### 3.4 Network (`monitorNetwork`): live traffic, session totals, local IP, speed test
- **Rates** (`NetworkSampler`, V/Services/Metrics/NetworkSampler.swift): sum of 64-bit byte counters of every interface
  **except** names with prefixes `lo gif stf awdl llw nan utun bridge ap anpi p2p XHC vmenet tap tun` (`includeNetworkInterface`,
  MetricFormat.swift:492). `rate = delta/elapsed`; counter going backwards => 0 for that tick (no spike); first sample and any gap
  > **10 s** only (re)set the baseline and yield `nil` ("Measuring..."), but totals keep their value.
- **Session totals** = sum of positive deltas since monitoring started; survive counter resets/gaps (test expectations:
  `T/NetworkFeatureTests.swift:107-138`: nil counters give nil rate, totals unchanged; 14 s+ gap => nil rate then resumes; reset
  counters => rate 0, totals continue).
- macOS-only workaround: when inbound counters freeze while outbound moves for 2 consecutive samples the sampler switches download to
  per-process `nettop` data until the counter moves again (`NetworkCounterFallback`). Not needed on Linux.
- **Speed test** (`SpeedTest.swift`): Cloudflare `https://speed.cloudflare.com`; phases latency -> download -> upload; latency = best of 5
  `GET /__down?bytes=0` RTTs (ms); download = repeated `GET /__down?bytes=90000000` chunks for a 5 s time box; upload = one
  `POST /__up` of 100 MB zeros, 5 s time box; `Mbps = bytes*8/elapsed/1e6`; per-request timeout 20 s; ephemeral session, no cache. Any non-2xx or
  transport error => failed state (`Test failed`), never publishes a partial result (tests: `T/SpeedTestTests.swift`, 10+ cases: terminal state
  reached, 503 on latency/download/upload, error body never counted, stale time-box callbacks ignored, cancel cancels time boxes).
  Cancel returns to idle. Only user-triggered; this and update checks are the only network use.
- **Local IP**: IPv4 of UP+RUNNING non-virtual interfaces, labelled with the system's friendly name when known (`T/NetworkAddressTests.swift`).
- **Per-app network**: panel-only (see 2.2); not available without elevated tools on Linux (section 9).
- Keys: `monitorGraphNetwork`, `monitorNetSpeed/Apps/Totals/Addresses/Test`, `networkSpeedUnit` (`bytes`|`bits`, default bytes; Settings control is a
  segmented "MB/s | Mbps" picker titled "Network speed unit"), `menuBarNetwork`, `menuBarNetworkUploadFirst`.

### 3.5 Disk (`monitorDisk`)
- **Volumes listed** (`DiskSampler.mountedVolumes`, DiskSampler.swift:150+): mounted volumes excluding hidden ones, **local only**, with total capacity > 0.
  Sorted: internal first, then `/` first, then name (natural order). Reading per volume: name, mount path, uuid, fs label, total, free, used,
  purgeable (free "for important usage" minus raw free), internal/removable/ejectable, SMART summary (diskutil), read/write B/s and session totals.
- **Usage** `usedFraction = used/total` where used = physical used (total - raw free); free shown = "available incl. purgeable"; purgeable shown if >= 500 MB.
- **IO rates**: cumulative bytes read/written per *whole physical disk* (not per volume); delta/elapsed; a counter decrease => 0 (no spike);
  sample gap > **15 s** => baseline only (rate nil, totals keep). The graph/menu-bar activity sums unique physical disks (APFS volumes sharing one store
  are counted once, `uniqueIODevices`).
- **Eject exclusions** (`diskEjectExcludedVolumes`, string array of volume names/UUIDs/mount paths, case-insensitive, de-duplicated): a drive in the
  list is skipped by "Eject all disks" (panel button and Quick Toggles). Strings: "Excluded drives", "Add drive...", "Other drive name...", "Remove",
  placeholder "Drive or volume name", caption "Drives in this list are never unmounted when using Eject all disks." This is an eject feature, not a
  monitor filter; it does not hide a disk from the monitor. Defer to the Quick Toggles / eject work.
- **Menu bar** (`menuBarDiskStyle`): `percent` (default, "Used percentage", label `DSK 63%`), `free` ("Available space", `DSK 245 GB`), `used`
  ("Used space"); reserved width "100%" or "1000 GB". Uses the first *internal* volume (else first). Activity block: two stacked lines `R<rate>` / `W<rate>` (compact, 5 chars).
- Keys: `monitorShowDisk`, `monitorDisk*` (5 items), `monitorGraphDisk`, `menuBarDiskUsage`, `menuBarDiskActivity`, `menuBarDiskStyle`, `monitorAlertDisk`, `monitorAlertDiskFreePercent`.

### 3.6 Power (`monitorPower`): battery health, time remaining, power draw
- Presence: internal battery only if the AppleSmartBattery service exists and `BatteryInstalled != false`; desktops hide every battery block (charge, temp,
  battery, remaining, health, alerts, battery menu items); system/adapter watts may still show.
- **Charge %** = `round(CurrentCapacity / MaxCapacity * 100)` (`PowerSampler.sample`, lines 74+; same formula in `SystemInfo.batterySnapshot`).
- **Battery flow (W)** = `Voltage(V) * Amperage(A)`, signed: + charging, - discharging; shown only if V>0 and I != 0.
- **System power** = SMC `PSTR` in `(0,1000)` W; if absent and unplugged and battery flow < 0 then `-batteryWatts`; if plugged in with no sensor, nothing
  (`MetricFormat.systemPowerWatts`, 356-362; tests: independent sensor kept while plugged in, never mirrors adapter input). **Adapter power** = SMC `PDTR`;
  **adapter rating** = `AdapterDetails.Watts` -> caption "%@ max".
- **Battery health formula**: preferred = macOS "Maximum Capacity" percent parsed from `system_profiler SPPowerDataType -json`
  (`sppower_battery_health_maximum_capacity`, accepts "95%", 95, nested keys, ignores 0/placeholder; refreshed at most every 30 min on a utility queue,
  5 s timeout; `MaxCapacityProbe.swift`). Fallback = `min(100, fullChargeCapacity / DesignCapacity * 100)` with fullCharge =
  `NominalChargeCapacity ?? FullChargeCapacity ?? AppleRawMaxCapacity`. Displayed as `round(health)%` with caption `<cycleCount> cycles` ("Cycles" label in details).
- **Time remaining**: system estimate only (IOPS `TimeToEmpty` minutes); shown only when **not external and not charging**; valid if `1 <= minutes < 10080` (7 days),
  otherwise treated as "calculating" (negative sentinel); formatted `"%dh %dm"` from `Int(seconds/60)` (min 1 minute, hours not zero-padded: `3h 5m`, `1h 0m`, `0h 1m`).
  While calculating the panel shows `...` with caption "Calculating...", the menu bar shows `...` too.
- **State machine** (`BatteryPowerSupport`): charging > external power (adapter present, not charging: full or limit-held) > on battery > unavailable. The bolt glyph
  belongs to *external power*, not only to "charging" (tests: held-at-limit and full-on-adapter still show the bolt; unplugged never does).
  Menu-bar battery glyph by charge: >=85 full, 60-84 three-quarter, 35-59 half, 10-34 quarter, <10 empty; bolt variant whenever charging or on adapter.
- **Battery temperature**: SMC `TB*` keys max in `(1,125)`; displayed in the Power card and as `BAT 31°`.
- **Low-battery colour in menu bar**: red `.low` / amber `.early` from the island's `notchLowBattery*` settings (defaults 10 % / 20 %, early off, tint off), never while on
  external power (`NotchSupport.batteryWarning`, NotchSupport.swift:1628-1680; `T/MenuBarBatteryWarningTests.swift`). That belongs to the Island phase; the monitor merely tints.
- **Peripheral batteries** (HID services every 15 s + Bluetooth profiler/GATT cached 5 min, 60 s in background): accepted only if named, not built-in, percent 0..100 integer;
  kinds keyboard/mouse/trackpad/audio/device by name/minorType/HID usage; AirPods-like devices report the **lowest component** (left/right/case); duplicates collapsed by id and by
  `name|kind`; sorted by percent ascending, then kind, then name. Menu bar block: label = lowest device's `KBD|MOU|TRK|AUD|PER`, value `"NN%"` + `"+K"` (K = min(9, others)), reserve `100%+9`.
  Lifecycle tests (`T/PeripheralBatteryLifecycleTests.swift`) cover the **low-battery episode** logic of the island accessory warning (fresh-baseline, no replay, sleep-safe) - Island phase, not Phase 2.
- Keys: `monitorShowPower`, `monitorSysBattery`, `monitorPwrTemperature/System/Adapter/Battery/TimeRemaining/Health`, `monitorGraphPower`, `monitorGraphBattery`,
  `menuBarPower`, `menuBarBattery`, `menuBarBatteryTime`, `menuBarBatteryTemperature`, `menuBarPeripheralBattery`, alerts `monitorAlertBattery(+Percent)`, `monitorAlertBatteryTemperature(+Threshold)`.
- **Energy-hungry apps** = see headline 5. Sum per app of its CPU % (machine-normalised) and GPU %, rows `>= 2`, sorted desc, capped 100, cached for `max(0.5, 0.8*interval)` s;
  `energyAppsIdle` text when empty. Rows are clickable (activate app) and offer "Force quit" when the Kill Process feature is installed; same grouping as CPU.

### 3.7 Connected devices (`connectedDevices`)
- **What**: external USB peripherals on the bus. Included: anything with non-zero vendor/product id that is not built-in (`Built-In` / `non-removable`), not a hub
  (`bDeviceClass 9`), not a billboard device (class 17). Excluded: root controllers. Deduplicated by a stable id
  (`vendor-product-registryID`, falling back to serial, then `locationID`, then name). Sorted by name (case-insensitive). Name = USB product string
  (empty string if missing, UI substitutes "USB Device"); vendor optional.
- **UI**: System-card row `Connected Devices ... N >` (no row detail inline); detail view lists `name  vendor`; empty = "No external devices connected". Accessibility value
  "1 device connected" / "%d devices connected". Menu bar: label `USB`, value = count, reserve `99`. No battery information at all.
- Hub description (V strings): "Count connected external USB peripherals". Panel row gate: `monitorSysConnectedDevices` (default on); menu bar: `menuBarConnectedDevices` (default off). Island and Settings preview read it too.
- Cadence: 2 s foreground, 10 s background.

---

## 4. Menu bar readouts (`MenuBarRenderer.swift`, `MenuBarSpacingSupport.swift`)

### 4.1 Which readings can be pinned (`MenuBarMetric`, lines 7-132; default order line 72-78 / `Defaults.defaultMenuBarMetricOrder`)
`cpu, cpuTemperature, gpu, gpuTemperature, memory, battery, batteryTime, batteryTemperature, peripheralBattery, network, diskUsage, diskActivity,
connectedDevices, power, fanSpeed`. All default **off** (keys `menuBarCPU` ... ; "the icon stays clean"). Order is user-draggable (`menuBarMetricOrder`, comma list; unknown ids
dropped, missing appended; legacy `temperature` expands to the three temperature ids). A metric renders only if its key is on, its hub feature available, and hardware
supports it (battery* need a battery; fan needs telemetry). Pins for an unavailable feature stay saved but stop rendering and sampling.

### 4.2 Block formats (compact "dense" preset is the only one; `menuBarPreset` = `dense`)
Each metric is a small image block: 6.6 pt label above a 12 pt semibold monospaced-digit value (stacked, ~21 pt tall).

| Metric | Label | Value format | Notes |
|---|---|---|---|
| cpu / gpu | `CPU` / `GPU` | `42%` | reserve `100%` |
| cpu/gpu temperature | `CPU°C` / `GPU°F` (label gets the unit) | `67°` | reserve `999°` |
| combined usage+temp (setting on, "values" mode only) | `CPU` | `42% 67°` | reserve `100% 999°`; if only temp: label `CPU°C` |
| memory | `RAM` | `61%` or empty with dot | optional coloured pressure dot (green/yellow/red/grey) left of value; `--%` when unknown |
| network | (two stacked lines) | `down-arrow1.2M` / `up-arrow320K` (or `Kb` units in bits mode) | upload line first if `menuBarNetworkUploadFirst`; block width reserves 5 chars/line |
| diskUsage | `DSK` | per `menuBarDiskStyle` | see 3.5 |
| diskActivity | (two stacked lines) | `R1.2M` / `W320K` | |
| battery | battery glyph + `NN%` | glyph from state (3.6), value clamp 0..100 | red/amber tint when low-warning; combined with temp -> block `BAT` `NN% 31°` |
| batteryTime | `BAT` | `3h 5m`, or `...` while calculating | reserve `99h 59m`; hidden on AC/charging |
| batteryTemperature | `BAT°C` | `31°` | |
| peripheralBattery | `KBD/MOU/TRK/AUD/PER` | `NN%` (+`+K`) | |
| connectedDevices | `USB` | `3` | reserve `99` |
| power | `PWR` | `9W` | reserve `99W`, no decimals |
| fanSpeed | `RPM` | per-fan values joined with `/` | phase 9 |

Unavailable readings simply render nothing (the block disappears); the status item itself keeps its slot for up to 5 consecutive empty refreshes in separate-item mode
(`emptyMetricRendersBeforeRemoval`) to avoid flicker.

### 4.3 Appearance and layout settings
- `menuBarMetricAppearance`: `values` (default) | `bars`. "Usage display: Values / Bars. Bars apply to CPU, GPU, memory and disk usage. Other readings stay numeric."
  Bars = vertical gauge 9-10 pt wide, 18-20 pt tall, 3-letter label stacked vertically left of it (`C P U`, `G P U`, `R A M`, `D S K`), fill height quantised to
  15/17 pixel steps; dashed mid-line if value missing; memory dot shown beside the bar when the pressure-dot style is on; disk bar only in `percent` style (else numeric).
- Bar colours/thresholds: `menuBarUsageBarNormalColor` `#64D2FF`, `...ElevatedColor` `#FFD60A`, `...CriticalColor` `#FF453A` (sanitised `#RRGGBB`, case-folded),
  `menuBarUsageBarMediumThreshold` 70 and `...HighThreshold` 90 (percent). Level = `>= high` critical, `>= medium` elevated, else normal; invariants medium in 1...99, high in 2...100 and `high >= medium+1`
  (`MenuBarUsageBarSupport.thresholds`). Settings UI labels: "Bar colors and limits", "Normal color", "Medium color", "High color", "Medium from", "High from"; steppers.
- `menuBarCombineTemperatures` (default true; only in values mode): "Combine usage and temperature - When usage and temperature for the same item are enabled, show them in one block."
- `menuBarSeparateMetrics` (default false): "Separate metrics into their own items" - one status item per active metric, each clickable to its detail view.
- `menuBarMetricSpacing`: `standard` | `compact` (default **compact**); "Menu bar spacing". Compact reserves only the current digit count (min 2 digits, session high-water
  mark per label) so widths do not wobble; standard reserves the metric's maximum width.
- `menuBarHideIconWithMetrics` (default false): "Hide the app icon while metrics are shown"; icon returns when a signal needs it.
- `menuBarLabelStyle` `compact|classic` and `menuBarPreset` are legacy/internal (compact/dense only effectively).
- Settings page "In the menu bar": caption "Choose what appears next to the icon in the menu bar." tiles (drag to reorder, checkmark to show) with per-tile options
  (memory: Pressure dot; network: Upload above download; disk: display picker), a live preview pinned at the top, then the style card. Network speed in the bar follows `networkSpeedUnit`.
- Sampling for pins runs at the **background cadence** (table 1.2): CPU/memory/network every tick, others slower; bar redraws only on a published snapshot.

---

## 5. Alerts (`MonitorAlertService.swift`, `SustainedAlertGate.swift`, `MonitorAlertsControls.swift`)

All alerts default **off**; each only counts while its metric feature is installed (and for battery alerts a battery exists). Enabling any alert starts the sampler
(`setAlertsActive`) and requests notification permission. Panel version is a checkbox list; Settings version is tiles with a stepper for the limit.

| Alert | Key (bool / threshold) | Default threshold | Allowed range (step) | Condition | Title | Body (format) |
|---|---|---|---|---|---|---|
| High CPU | `monitorAlertCPU` / `monitorAlertCPUThreshold` | 90 % | 50-100 (5) | CPU usage `>= threshold` **held >= 12 s** over distinct fresh samples | "High CPU" | "CPU stayed above %d%% for a few seconds." |
| High CPU temperature | `monitorAlertCPUTemperature` / `...Threshold` | 90 C (stored in C, shown in chosen unit) | 70-105 (5) | CPU temp `>=` threshold held >= 12 s | "Hot CPU" | "CPU reached %@." (e.g. `90 °C` / `194 °F`) |
| Critical memory pressure | `monitorAlertMemory` | n/a | n/a | pressure level == critical (single reading) | "Critical memory" | "Memory pressure reached the critical level." |
| Low disk space | `monitorAlertDisk` / `monitorAlertDiskFreePercent` | 10 % free | 5-30 (5) | first volume with `total >= 10 GB (10,000,000,000)` and `free/total*100 < threshold` | "Low disk space" | "%@ has less than %d%% free." (volume name, threshold) |
| Low battery | `monitorAlertBattery` / `monitorAlertBatteryPercent` | 15 % | 5-50 (5) | has battery, **not charging**, charge `<= threshold` | "Low battery" | "Battery is at %d%%." |
| High battery temperature | `monitorAlertBatteryTemperature` / `...Threshold` | 40 C | 30-50 (5) | battery temp `>=` threshold held >= 12 s | "Hot battery" | "Battery reached %@." |

- **Sustained gate** (`SustainedAlertGate`): `shouldAlert(reading, threshold, readAt)`; below threshold / nil reading / nil readAt resets the window; a repeat of the same
  `readAt` (carried value) is ignored; first hot sample opens the window, an alert is allowed when `readAt - heldSince >= 12 s`; time base is monotonic *uptime* that stops
  during sleep. Tests (`T/MetricsFeatureTests.swift:797-837`): 99 at t=100 no, t=108 no, t=112 yes; same reading served 60 times never alerts; cooling resets the window and it must
  re-accumulate 12 s; missing reading or time never alerts. Out-of-range stored thresholds snap to the default (`sanitizedPercent` falls back to the default, not a clamp).
- **Cooldown** (`monitorAlertCooldownMinutes`, default 15, allowed {2,5,15,30,60}, others -> 15): per-alert-kind; a second alert of the same kind within `minutes*60` s is dropped;
  different kinds are independent. Settings row label "Repeat the same alert after" with items "2 minutes / 5 minutes / 15 minutes / 30 minutes / 1 hour"; row disabled while no alert is on.
  The cooldown is the *only* hysteresis: there is no "recovered" notification and no re-arm threshold.
- Caption: "Alerts fire when their selected limits are reached. CPU use and temperature alerts ignore spikes shorter than about 12 seconds. The repeat setting only limits repeats of the same alert."
  Denied-permission warning: "Notifications for Vorssaint are off in System Settings, so alerts cannot appear." (rechecked ~1 s after an alert is toggled).
- Labels in Settings: "High CPU" (limit "CPU above"), "High CPU temperature" ("Temperature above"), "Critical memory pressure", "Low disk space" ("Free space below"),
  "Low battery" ("Battery below"), "High battery temperature" ("Temperature above"). Section title "Alerts".
- Notifications go through `Notifier.post(title:body:)` (V/Services/Notifier.swift): a plain user notification (title + body, requested with alert+sound authorization); dropped silently with a log line when authorization is not granted. Alert text carries no action buttons.

---

## 6. Complete key table (V/Core/Defaults.swift)

| Key | Type | Default | Range / values | Meaning |
|---|---|---|---|---|
| `monitorIntervalSeconds` | int | 2 | {1,2,5}, else 2 (lines 1141, 2445) | base sample interval; "Update every 1 second / 2 seconds / 5 seconds" |
| `temperatureUnit` | str | `celsius` | celsius\|fahrenheit | all temperature display; stored values stay C ("Temperatures": °C / °F segmented) |
| `networkSpeedUnit` | str | `bytes` | bytes\|bits (anything else = bytes) | live network speed unit everywhere |
| `monitorMemoryMetric` | str | `used` | used\|app | "Measure memory as" - Memory Used / App Memory |
| `monitorShowSystem/Network/Disk/Power` | bool | true | | whole card visible in the panel |
| `monitorSysTemps/CPU/CPUCores/GPU/Memory/Uptime/ConnectedDevices` | bool | true | | System card items (`monitorSysAlerts` true but unused in panel, `monitorSysBattery` = Power-card charge row) |
| `monitorNetSpeed/Apps/Totals/Addresses/Test` | bool | true | | Network card items |
| `monitorDiskUsage/Activity/SMART/Protection/Tools` | bool | true | | Disk card items |
| `monitorPwrTemperature/System/Adapter/Battery/TimeRemaining/Health`, `monitorSysBattery` | bool | true | | Power card items (`monitorPwrTemperature` migrated from `monitorSysTemps` once, line 2113) |
| `monitorGraphCPU/GPU/Memory/Network/Disk/Power/Battery` | bool | true | | per-graph visibility |
| `monitorGraphScale` | bool | true | | dashed ceiling rule + label on every graph ("Show graph scale") |
| `panelSystemOrder/NetworkOrder/DiskOrder/PowerOrder` | str | "" | comma ids | block order (canonical when empty) |
| `menuBarCPU/GPU/Memory/Network/Power` | bool | (registered false/absent=false) | | pins |
| `menuBarCPUTemperature/GPUTemperature/BatteryTemperature/Battery/BatteryTime/DiskUsage/DiskActivity/PeripheralBattery/ConnectedDevices/FanSpeed` | bool | false | | pins |
| `menuBarMetricOrder` | str | `cpu,cpuTemperature,gpu,gpuTemperature,memory,battery,batteryTime,batteryTemperature,peripheralBattery,network,diskUsage,diskActivity,connectedDevices,power,fanSpeed` | sanitised | pin order |
| `menuBarMetricAppearance` | str | `values` | values\|bars | usage display |
| `menuBarUsageBar{Normal,Elevated,Critical}Color` | str | `#64D2FF` `#FFD60A` `#FF453A` | `#RRGGBB` | bar colours |
| `menuBarUsageBar{Medium,High}Threshold` | int | 70 / 90 | medium 1-99, high 2-100, high>medium | bar colour switch points |
| `menuBarCombineTemperatures` | bool | true | | combine usage+temp (values mode) |
| `menuBarSeparateMetrics` | bool | false | | one item per metric |
| `menuBarMetricSpacing` | str | `compact` | standard\|compact | |
| `menuBarHideIconWithMetrics` | bool | false | | |
| `menuBarMemoryStyle` | str | `percent` | dot\|percent\|both | |
| `menuBarDiskStyle` | str | `percent` | percent\|free\|used | |
| `menuBarNetworkUploadFirst` | bool | false | | |
| `monitorAlertCPU/CPUTemperature/BatteryTemperature/Memory/Disk/Battery` | bool | false | | alerts |
| `monitorAlertCPUThreshold` / `...CPUTemperatureThreshold` | int | 90 / 90 | 50-100 / 70-105 | |
| `monitorAlertBatteryTemperatureThreshold` / `...DiskFreePercent` / `...BatteryPercent` | int | 40 / 10 / 15 | 30-50 / 5-30 / 5-50 | |
| `monitorAlertCooldownMinutes` | int | 15 | {2,5,15,30,60} | |
| `diskEjectExcludedVolumes` | [str] | [] | | Eject-all exclusions (not a monitor filter) |
| `panelShowFanControl`, `fanControl*` | | | | phase 9 |

Sanitising rule everywhere: an out-of-range/unknown stored value silently reverts to the default (`sanitized*`, Defaults.swift:2445-2560); settings pages re-sanitise on appear.

---

## 7. User-facing strings worth reusing (enUS; Turkish in parentheses where Vorssaint already has it)

Sections: "System" (Sistem), "Network" (Ag), "Disks" (Diskler), "Power" (Guc), "Monitor" (Monitor), "Temperatures" (Sicakliklar), "Hardware usage" (Donanim kullanimi), "Memory" (Bellek),
"Pressure" (Basinc), "Compressed" (Sikistirilmis), "Cached files" (Onbellekteki dosyalar), "Swap used" (Kullanilan takas), "Normal / Caution / Critical" (Normal / Dikkat / Kritik),
"Sensors unavailable on this Mac", "Open Activity Monitor", "Up for" (Calisma suresi), "Measuring..." (Olculuyor...), "Apps using CPU", "Logical CPU cores", "Per core", "Core %d", "Super/Performance/Efficiency".
Network: "Download / Upload", "This session", "Apps using network", "No apps using network now", "IP addresses", "Local IPv4", "Live speed", "Session totals", "Speed test", "Test again", "Testing...", "Test failed",
"Latency", "Network speed unit". Disk: "Select disk", "used", "available", "purgeable", "Internal/External", "Read/Write", "Total read/Total written", "Health", "Power cycles", "Power on hours",
"Eject / Eject all / Ejecting... / Ready to remove / Could not eject / Eject before unplugging. / No external disk ready to eject.", "No mounted disks found.".
Power: "Battery", "Charge", "Battery health", "Cycles", "Adapter", "Plugged in", "%@ max", "Charging", "On battery", "Battery time remaining", "System estimate", "Calculating...", "Battery temperature",
"Peripheral battery", "No devices found", "Apps using significant energy", "No significant energy use", "Power metrics unavailable on this Mac".
Menu bar page: "In the menu bar", "In the panel", "Readings and alerts", "Update every", "Show graph scale", "Graphs", "Usage display / Values / Bars", "Show in panel", "Hidden", "Hide from panel",
"Open a block to choose what it shows.", "Drag to reorder the panel sections and use the eye to show or hide each one.", page description "What the menu bar and the panel show about your Mac, and when to warn you."
Connected: "Connected Devices", "No external devices connected", "USB Device", "1 device connected", "%d devices connected", label "USB".
Alerts: section 5 (Turkish alert strings exist verbatim in `V/Core/FeatureStrings.swift` tr block, e.g. "Yuksek CPU", "CPU birkac saniye boyunca %d%% uzerinde kaldi.", "Kritik bellek", "Dusuk disk alani", "Dusuk pil").

---

## 8. Edge cases and invariants pinned by tests

- Region decimal: pt_BR gives `1,5 KB` while `21 °C` is unchanged (MetricsFeatureTests:23-26). Graph ceilings, compact-rate width <= 5 chars across a sweep 0.1 B/s..1e14 B/s in both units.
- Counter resets give 0, not spikes (disk read/write and network). Disk "SMART" parsing: NVMe data units x 512,000 B; Kelvin temps (>150) converted, invalid ignored, health = 100 - percentage_used clamped 0..100.
- File-system labels (`DiskSupport.fileSystemLabel`): known tokens map to apfs "APFS", hfs "HFS+", exfat "exFAT", ntfs "NTFS", msdos "FAT12/16/32" (by name) else "FAT", cd9660 "ISO 9660"; any other token of 2-6 letters/digits containing a letter is upper-cased (so `ext4` -> "EXT4", `btrfs` -> "BTRFS"), longer driver names, single letters, digit-only and empty tokens give no tag.
- Battery: negative/zero or >= 7-day time estimates are "calculating"/hidden; charging or external power hides the time row; huge/NaN/negative device percentages are rejected rather than clamped (no crashes on 1e308).
- System power must not mirror adapter input and must not claim total draw from battery flow while plugged in.
- Memory used clamps to total; app memory is 0 when purgeable > internal; zero total/page size => 0; tagged-storage larger than RAM rejected.
- Sampler plan tests (`T/SystemMonitorPlanTests.swift`): USB read only when a surface shows it; per-core read only with panel open + CPU row + Per core on + feature installed; uninstalled feature never read even for the Settings preview.
- Cadence tests (`T/NetworkFeatureTests.swift` end): peripheral battery wakes once per minute in the background, temperature once per 15 s, fan 5 s, disk <= 10 s, wake = GCD of strides, foreground = every tick.
- Peripheral lifecycle: cached Bluetooth data never refreshes its own timestamp when HID is re-read; turning observation off cancels in-flight reads and late callbacks cannot publish.
- CPU gap rule: 60 s between reads => no value, drops carried value; sampling resumes with the next pair (`SystemMonitorCPUTests`).

---

## 9. Linux mapping notes

### 9.1 What exists on THIS machine (Dell, i7-8750H 12 threads, Intel UHD 630 + NVIDIA GTX 1050 Ti via nouveau, Ubuntu 24.04, kernel 7.0)
- `hwmon`: hwmon0 `AC`; hwmon1 `acpitz_0` (temp1 25 C, useless); hwmon2 `BAT0` (in0_input mV, curr1_input uA); hwmon3 `ucsi_source_psy_USBC000:001`; hwmon4 `pch_cannonlake_1`
  (56 C); **hwmon5 `coretemp`** (temp1 "Package id 0", temp2..7 "Core 0..5", with `_max` 100 C `_crit` 100 C); hwmon6 `iwlwifi_1_8`; **hwmon7 `nouveau`** (temp1_input, 69 C, max 95, crit 105);
  hwmon8 `hidpp_battery_0` (Logitech mouse, no readings). Thermal zones 0-9 incl. `x86_pkg_temp` (91 C), `acpitz`, `TSKN`, `NGFF`... use hwmon, not thermal_zone, as the primary source.
- `/sys/class/power_supply`: `AC` (Mains, online), `BAT0` (Li-ion, **charge-based**: `charge_full_design` 3,684,000 uAh, `charge_full` 100,000, `charge_now`, `capacity` 23, `voltage_now`, `current_now`
  1000 uA, `cycle_count` 0, **no** `power_now`/`energy_*`, `charge_control_end_threshold` present), `ucsi-source-psy-*`, `hidpp_battery_0` (only `capacity_level=Normal`, no `capacity`).
  UPower derives `energy-full 1.52 Wh` vs `energy-full-design 56.0 Wh` => "capacity 2.7 %" (this battery is basically dead/firmware-confused; `energy-rate 0.0152 W`, `time to full 3.2 days`):
  **a good fixture for plausibility checks** (clamp to 100, treat tiny rates and 0 cycle count as "unknown").
- `/proc/pressure/{cpu,io,memory}` exist (no `irq`); memory PSI currently `some avg10=0.00`. `swapon`: 4 GiB `/swap.img`, 1.7 GiB used. `Zswap/Zswapped` lines exist in /proc/meminfo (0 here).
- `which`: `sensors`, `upower`, `lsusb`, `bluetoothctl`, `iostat` present; **no `nvidia-smi`** (nouveau driver: only temperature via hwmon, no utilisation), no `intel_gpu_top`, no `smartctl`, no `nvme`.
  `nvidia-smi --query-gpu=...` => "command not found". i915 exposes `/sys/class/drm/card1/gt/gt0/rc6_residency_ms` and `gt_cur_freq_mhz`; perf PMU `i915` exists but `perf_event_paranoid=4` blocks unprivileged use.
  RAPL `/sys/class/powercap/intel-rapl:0/energy_uj` is root-only (0400).
- Network: `lo`, `enp59s0` (down), `wlp0s20f3` (up, 192.168.0.19/24). Disks: `sdb` (root ext4 233 GB, ESP vfat), `sda` unmounted partition; ~30 snap `loop*` squashfs mounts (must be filtered out).
- USB: Logitech Unifying receiver, webcam, fingerprint reader, Intel Bluetooth controller (internal, but on the USB bus) and root hubs - a naive `lsusb` count would be 5 "devices", mostly built-in.
- UPower objects include `battery_BAT0`, `battery_hidpp_battery_0` (mouse; percentage 55 % flagged "should be ignored" because it is derived from `battery-level: normal`) and
  `keyboard_dev_DC_E7_5D_58_A7_48` (Pebble K380s via BlueZ, 100 %). `bluetoothctl info` prints `Battery Percentage: 0x64 (100)` (BlueZ Battery1).

### 9.2 Source per metric
| Metric | Linux source | Match quality / notes |
|---|---|---|
| CPU % | `/proc/stat` first `cpu` line: busy = user+nice+system+irq+softirq+steal, total = busy+idle+iowait (decide whether iowait is busy; htop counts it idle) | exact. Keep 12.5 s gap rule |
| Per-core | `/proc/stat` `cpuN` lines; group by `/sys/devices/system/cpu/cpu*/topology/core_id` or hybrid core types (`cpu_core`/`cpu_atom` in `/sys/devices/cpu_core/cpus`) | Apple "Super/Performance/Efficiency" -> "Performance/Efficiency" on Intel 12th gen+; else one "CPU" group. Show SMT siblings as separate logical cores |
| CPU temp | hwmon `coretemp` (max of `Core N`; fallback `Package id 0`), AMD `k10temp` `Tctl`/`Tdie`, ARM thermal zones; ignore values outside [10,125) | Equivalent to "hottest core". Prefer hwmon over `thermal_zone` (acpitz is a board sensor) |
| GPU usage | NVIDIA proprietary: `nvidia-smi --query-gpu=utilization.gpu,temperature.gpu` (or NVML); AMD: `/sys/class/drm/card*/device/gpu_busy_percent` + hwmon `amdgpu` `temp1_input`; Intel: no unprivileged % (i915 RC6 residency inverse is a rough busy proxy; `intel_gpu_top` needs CAP_PERFMON); nouveau: temperature only | `support: partial`. Show "-" and hide the GPU usage bar when no usage source; still show temperature when hwmon has it (this machine: 69 C) |
| GPU per-app | `nvidia-smi pmon`/`--query-compute-apps`, `/proc/<pid>/fdinfo` `drm-engine-*` (amdgpu, i915, xe expose it) | partial; optional |
| Memory used | Prefer `MemTotal - MemAvailable` ("Memory Used"); **App memory** ~ `AnonPages (+ Shmem)`; **Cached files** = `Cached + Buffers` (or `SReclaimable` included) | no wired/compressed equivalents; **Compressed** = `Zswap`/zram `mm_stat` (`/sys/block/zram0/mm_stat` compressed bytes) only if present, otherwise hide the row |
| Swap used | `SwapTotal - SwapFree` | exact |
| Memory pressure | PSI `/proc/pressure/memory`. Suggested map: Normal while `some avg10 < 10`; Caution `some avg10 >= 10` or `full avg10 >= 1`; Critical `some avg10 >= 40` or `full avg10 >= 10` (tune). Poll via `avg10`; gate alert on Critical held 2 reads | Not equal to macOS's kernel level; document as "memory stall". Fallback without PSI: `MemAvailable/MemTotal < 5 %` Caution, `< 2 %` Critical |
| Network rates | `/proc/net/dev` counters (64-bit on 64-bit kernels), same exclusion idea: skip `lo`, `docker*`, `veth*`, `br-*`, `virbr*`, `tun*`, `tap*`, `wg*`/VPN, `vmnet*`; count `wlp*/enp*/wwan*` | exact. Keep 10 s baseline gap |
| Local IP | `getifaddrs` / `ip -4 -o addr` on UP+RUNNING non-virtual ifaces (NetworkManager device name for the label: "Wi-Fi"/"Ethernet") | exact |
| Per-app network | needs eBPF/`nethogs`/netlink inet_diag + `/proc/<pid>/fd` mapping, privileged | **cannot match** unprivileged; ship the row as "unavailable" or omit (decision) |
| Speed test | same Cloudflare endpoints via `reqwest`/libsoup in the daemon | exact; keep opt-in, 5 s time boxes, 90 MB chunks, 100 MB zero upload |
| Disk usage | `statvfs` per mount from `/proc/self/mountinfo`; keep real block filesystems only (ext4, btrfs, xfs, f2fs, ntfs, vfat, exfat, zfs); skip `squashfs` (snaps), `tmpfs`, `overlay`, `efivarfs`, `fuse.*` except removable user mounts; dedupe bind mounts/btrfs subvolumes by `st_dev`; sort internal root first | no "purgeable"; hide. `usedFraction = (f_blocks - f_bfree)/f_blocks`, free = `f_bavail*f_frsize` (use bavail for "available") |
| Disk IO | `/proc/diskstats` sectors read/written x 512 on the whole device (`sdb`, `nvme0n1`), not partitions/loop/dm; map volume -> parent via `/sys/dev/block/<maj:min>`; sum unique parents | exact; keep 15 s gap rule |
| Disk SMART | `smartctl -j -a` needs root; NVMe `/sys/class/nvme/*/` has hwmon temp only | mostly unavailable -> show "SMART unavailable for this disk" (the string already exists); optional udisks2 `Drive.Ata.SmartStatus/Temperature` over D-Bus (user-readable) |
| Removable/eject | udisks2 (`Drive.Ejectable/Removable`, `Filesystem.Unmount`, `Drive.Eject`) | eject belongs to Quick Toggles phase; exclusions list = same UUID/label/mount-path match |
| Battery charge/state | UPower `org.freedesktop.UPower.Device` (`Percentage`, `State`, `TimeToEmpty/TimeToFull` in seconds, `Energy*`, `EnergyRate`, `Temperature` when exposed, `IconName`) on `/org/freedesktop/UPower/devices/battery_BAT0` or `DisplayDevice` | exact, signal-driven: subscribe to `PropertiesChanged` for the immediate refresh Vorssaint gets from power-source notifications |
| Battery flow W | `EnergyRate` (W, always positive) signed by `State` (charging +, discharging -); sysfs fallback `power_now`, else `current_now * voltage_now` (both uA/uV), sign from `status` | **ignore implausible values** (this BAT0 reports 1 mA / 0.015 W while charging) - require |W| > 0.5 or hide |
| System power | only derivable on battery (= discharge rate); on AC no non-root sensor (RAPL root-only; could use a polkit helper later) | **cannot match** "System W while plugged in"; hide row on AC |
| Adapter W | not exposed for ACPI mains; USB-C PD (`ucsi-source-psy`) gives `voltage_now`*`current_now` only when negotiated | hide row unless a PD source reports non-zero; no "max" rating |
| Battery health | `energy_full / energy_full_design` (UPower `Capacity`), else `charge_full / charge_full_design`; clamp to 100; cycle count `cycle_count` (hide if 0/absent) | Formula equals Vorssaint's fallback; no OS-smoothed "Maximum Capacity". Treat `Capacity < ~5 %` as suspicious but still display (it is what the hardware says) |
| Battery temp | hwmon rarely has it; UPower `Temperature` on some laptops; else hide | partial |
| Time remaining | UPower `TimeToEmpty` (s) while discharging (0 = unknown -> "Calculating..."); same `1 min .. 7 d` guard; format `Xh Ym` | exact; **time to full** (`TimeToFull`) available - optional extension |
| Charge threshold | `charge_control_end_threshold` (this machine has it) | not part of the monitor spec |
| Peripheral batteries | UPower enumerate devices where `Type` in {mouse, keyboard, headset, headphones, gaming-input, phone, bluetooth-generic...} and `PowerSupply == false`, skip when `Percentage` unknown or `BatteryLevel != None` (coarse "Normal/Low" levels give a fake %, e.g. the hidpp mouse here: show level text or skip); fallback BlueZ `org.bluez.Battery1.Percentage` | UPower already folds BlueZ Battery1 in. Reuse Vorssaint sort (lowest first), kind labels KBD/MOU/AUD..., `+K` suffix, 60 s background poll (UPower signals make polling unnecessary) |
| Connected USB | `/sys/bus/usb/devices/*` (`idVendor`, `idProduct`, `product`, `manufacturer`, `bDeviceClass`, `removable` attribute `unknown/removable/fixed`), or udev; filter hubs (class 09), root hubs (`usbN`, vendor 1d6b), billboard (class 11 hex 0x11), Bluetooth controllers (class `e0`) and `removable=fixed` internal devices (webcam, fingerprint reader) | `removable` is often `unknown`; heuristic: exclude device classes above + treat `removable=fixed` as built-in. Expect this machine to show only the Logitech receiver |
| Process list CPU/energy | `/proc/<pid>/stat` fields 14+15 (utime+stime, clock ticks, `CLK_TCK` 100), delta/elapsed/ncpu; group by app via cgroup (`/proc/<pid>/cgroup` -> `app-<id>-*.scope`, flatpak/snap scopes) and `.desktop` name/icon; `/proc/<pid>/comm` fallback | CPU exact. "Energy" = CPU% + GPU% like Vorssaint (no true energy impact); powertop-like data is root-only |
| Process list memory | `/proc/<pid>/smaps_rollup` `Pss` (preferred, closest to footprint) or `statm` RSS | PSS read is permitted for own processes only; root processes show nothing (acceptable) |
| Uptime | `/proc/uptime` (note: includes suspend? `CLOCK_BOOTTIME` yes) | exact |
| Notifications | `org.freedesktop.Notifications` / GNotification via the daemon | alerts' cooldown/gate logic reusable verbatim; uptime clock = `CLOCK_MONOTONIC` (stops in suspend, like macOS systemUptime) |

### 9.3 What cannot be matched (call out in UI/docs)
1. Unprivileged **system/adapter power draw while on AC** and adapter wattage rating.
2. **Per-app network** and true **energy impact** (only CPU+GPU share approximation).
3. **GPU utilisation** on nouveau/Intel without privileges (temperature-only / hidden). NVIDIA proprietary and AMD fine.
4. macOS-only: purgeable space, compressed memory (partial via zswap/zram), tagged memory, kernel pressure level, SMART via diskutil, "Maximum Capacity" smoothing, Apple core classes.
5. Disk SMART without root/udisks.

---

## 10. Fan control (phase 9) relation to the monitor UI
- Fan speeds are sampled by the same `SystemMonitor` plan (`needFanSpeed`, only if `fanControl` installed AND telemetry present, 5 s background / interval foreground); menu bar pin `menuBarFanSpeed`
  (label `RPM`, values `a/b`, default off), detail kind `fan` (rows `Fan N  XXXX RPM`), and a separate panel section `fanControl` right after Power (`panelShowFanControl`, a "Fan Control" card with BETA badge in
  Settings > Monitor "In the panel": "Show in panel" + "Beta. You may run into some bugs.").
- Monitor settings page order: In the menu bar -> In the panel (+ Fan Control card) -> "Readings and alerts" (interval, temp unit, network speed unit, memory metric, graph-scale toggle lives in the panel card).
- Linux: fan RPM from hwmon `fan*_input` (e.g. dell_smm_hwmon) - none present on this machine; leave the pin/section absent when no fan hwmon exists, same as Vorssaint's telemetry gating.

---

## 11. Open questions and recommended decisions for the controller
1. **`connected_devices` scope** (headline 1). Recommend: USB device list/count (parity) + Bluetooth peripheral batteries in the same card, so the existing Ubikit catalog description stays accurate; keep `menuBarPeripheralBattery`
   semantics under `monitor_power` only if you prefer strict parity (then update the catalog blurb).
2. History length: keep fixed 120 samples (parity) - optional Ubikit extension to expose it.
3. Memory pressure thresholds for PSI (suggested in 9.2) need a calibration pass; alert uses Critical only.
4. Whether to add `TimeToFull` ("charge time") to the Power card (catalog blurb says "charge time"). Parity = discharge only.
5. Per-app network: omit on Linux, or show "Unavailable" text. Recommend omit + hide toggle.
6. Panel layout: Ubikit has a single `system` tab; stack System / Network / Disk / Power cards in it, with the same per-card block toggles and edit-mode ordering keys (`panel-*-order`) mapped to GSettings strings.
7. GSettings schema naming suggestion: kebab-case of the Vorssaint keys (`monitor-interval-seconds`, `monitor-graph-scale`, `menu-bar-metric-order`, `monitor-alert-cpu-threshold`...), same defaults/ranges as section 6, with the same "invalid -> default" sanitising in the daemon.

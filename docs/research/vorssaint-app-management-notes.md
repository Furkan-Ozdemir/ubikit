<!-- DRAFT NOTES (paused 2026-11-28). Not the research document yet; see the 'Not done' list at the end. -->
# Phase 8 research: raw notes (paused 2026-11-28, NOT the final doc)

These are notes, not the research document. docs/research/vorssaint-app-management.md was never started.
Paths: V/ = vorssaint-ref/Sources/Vorssaint/. The target format is docs/research/vorssaint-daily-tools.md (Turkish
prose, enUS quotes, a §0 key findings list, one section per feature, Linux mapping, summary table, §12 open questions).

## Vorssaint catalog facts
- V/Core/FeatureCatalog.swift:30-31 ids: cleaner, uninstaller, homebrew, appUpdates, killProcess, portManager.
- :217 isBeta = fanControl || killProcess. :469-488 installedByDefault: cleaner/uninstaller/homebrew/appUpdates true;
  killProcess, portManager false.
- Permissions :376-379: cleaner [FDA, filesAndFolders, notifications]; uninstaller [FDA, automationFinder];
  homebrew [automationTerminal, appManagement]; appUpdates [notifications, appManagement]; kill/port none.
- Hub descriptions, V/Core/FeatureHubStrings.swift:357-359: "Clear caches and junk files", "Remove apps and their
  leftovers", "Keep Homebrew packages up to date".

## "Messaging downloads" = WhatsApp downloads, a sub-tool of Cleaner
- V/Core/Defaults.swift:259-287 keys, defaults :1355-1381; migration :2154-2167 (it used to sit in Cleaner for
  everyone, now off by default unless already used). FeatureHubSettings.swift:1144-1150 appends its description to the
  cleaner's. CleanerView.swift:31-34 has a Picker switching Cleaner / WhatsApp downloads.
- Detection: top level of ~/Downloads only; LSQuarantineAgentName == "WhatsApp" (WhatsAppDownloadManager.swift:278-330).
  Fingerprint device:inode, exclusions list. Categories image,video,audio,document,archive,other (Support.swift:9-13);
  default image,video,audio; retention 1/2/7/14/30 days, default 7 (:31, :53); "old enough" needs BOTH download date
  and mtime past the cutoff (:170-178); includeExisting=false means automation only touches files downloaded after
  automation was turned on (:191-208). Daily automatic pass at 09:00 with missed-run catch-up (:210-226), defers 600 s
  if the user is reviewing (Scheduler.swift:100-145). Everything goes to the Trash.
- Organizer (experimental): watches Downloads, waits 1/5/15/60 min (default 5) for stability, moves to a chosen folder
  (layout flat/category/month), SHA-256 duplicate detection, duplicate action trashNew/keepBoth/replaceExisting,
  undo for 7 days (Support.swift:32-34; Organizer.swift:1-30).
- Strings: "WhatsApp downloads" / tr "WhatsApp indirmeleri", "Keeps WhatsApp files in Downloads under control"
  (V/Core/WhatsAppDownloadStrings.swift:71-74, 282).
- Linux gap to write up: no native WhatsApp client and no quarantine agent xattr. Candidates: Chromium-family
  browsers write user.xdg.origin.url / user.xdg.referrer.url (WhatsApp Web blob URLs from web.whatsapp.com); Firefox
  does not by default; Telegram Desktop uses ~/Downloads/Telegram Desktop/. NOT yet verified locally with getfattr.

## cleaner (V/Services/Cleaner/*, V/UI/Cleaner/CleanerView.swift)
- Categories (CleanerSupport.swift:17-18): leftovers, loginItems, caches, logs, developer, trash, deviceBackups,
  screenshots. Display groups (CleanerView.swift:167-205): safe = loginItems, safeCaches, logs, developer
  (prechecked); optional = leftovers, otherCaches, deviceBackups, screenshots, trash (unchecked).
- Policy (CleanerPolicy.swift): precheck leftovers=false, loginItems=true, logs=true, developer=true, backups=false,
  screenshots=false; screenshot age 7/14/30/60/90, default 30, 0 = off; hidden cache prefixes (:62-73), sensitive
  (:78-80), safe plain names homebrew,pip,node-gyp,yarn,npm,google,electron,cypress,typescript,puppeteer (:94-97);
  Apple caches listed but never prechecked (:104-112).
- Safety model JunkCleaner.swift:14-28: review first, Trash not delete (Trash emptying is the one permanent action),
  never guess against a living app, scoped roots only, symlinks never followed, file identity (dev:inode) rechecked
  before removal; critical path set + depth >= 4 guard (:257-284). Trash emptied FIRST (:195-201). Root-owned items
  escalate via Finder (admin prompt) only when attended (:225-244). Leftover = bundle-ID-shaped direct child of fixed
  Library roots whose owner is not installed/running/Apple/shared infra (:384-494, CleanerSupport.swift:43-71, 206-236).
  Orphan launch plists need two signals (:496-530). Sizes sorted desc.
- Schedule: off/daily/weekly, default off, 09:00, weekday 2 (Monday), notify true (Defaults.swift:1346-1354).
  CleanerScheduler.swift: only the prechecked safe part, unattended never escalates, missed run -> +120 s, user
  session in progress -> retry in 600 s, timer tolerance 5 s, wake/timezone/clock observers, notification even when
  nothing was found. First enable never catches up (CleanerSchedule.swift:178-186).
- enUS strings Localization.swift:3345-3393 (e.g. "Clean up your Mac", "Safe cleanup", "Optional, review first",
  "Automatic cleanup", "Cleans only the safe part on its own at the chosen time and sends everything to the Trash.").
  Turkish: Strings+Turkish.swift:950-991.
- Linux mapping ideas (not yet verified): ~/.cache/* per entry (thumbnails ~/.cache/thumbnails prechecked),
  ~/.local/share/Trash (already Phase 6 quick_toggles via gio trash:///, desktop/trash.rs), user journal is not
  user-deletable (journald vacuum is root), apt cache /var/cache/apt/archives needs root (PackageKit has no "clean"
  role; helper is read-only by charter: Phase 2 spec 2026-10-13 §9.1 item 3), developer: ~/.cargo/registry/cache,
  ~/.npm/_cacache, ~/.cache/pip, ~/.gradle/caches; leftovers: ~/.config, ~/.local/share, ~/.cache, ~/snap/<name>
  (removed snaps; snapd keeps snapshots), ~/.var/app/<id> (flatpak) matched against installed desktop ids/packages.
  Orphan autostart: ~/.config/autostart/*.desktop whose Exec binary is gone.

## uninstaller (V/Services/Uninstall/*, V/UI/Uninstall/UninstallerView.swift, V/UI/MenuPanel/PanelUninstallerView.swift)
- Flow: drop an app or "Choose app…" picker (search) -> scan -> categorized list (app, support, caches, preferences,
  containers, logs, state, other; AppUninstaller.swift:35-38) -> "Move to Trash" -> "Done!" "%@ removed".
- Confidence exact (prechecked) vs related (unchecked, "Optional, review first") (UninstallerSupport.swift:40-46,
  290-356). System apps and Vorssaint itself refused (:128-150). Running app terminated before removal
  (AppUninstaller.swift:239-247). Ownership revalidated at removal (:305-347); stubborn items via Finder admin prompt
  (:349-370). Homebrew-cask apps: extra confirmation, brew uninstall first, then the rest
  (:390-455; "Homebrew will uninstall %@. Configuration files may remain on the system.").
- Vorssaint already scans ~/.config, ~/.cache, ~/.local/share with exact bundle-ID matches only
  (UninstallerSupport.swift:451-500).
- enUS strings Localization.swift:2707-2749; Turkish Strings+Turkish.swift:312-333.

## package_manager = Vorssaint "homebrew" (V/Services/Homebrew/*, V/UI/MenuPanel/PanelHomebrewView.swift, V/UI/Settings/HomebrewSettings.swift)
- Installed list (brew info --json=v2 --installed), outdated (brew outdated --json=v2), search per kind
  formula/cask, details, install/uninstall/upgrade/upgrade all/update Homebrew, cancel, streamed log
  (HomebrewSupport.swift:305-396). Confirmation dialogs for each (Localization.swift:2819-2828). Dependency grouping +
  "No longer needed" orphans (HomebrewSupport.swift:128-185; strings ~:2792-2795). Popularity from
  formulae.brew.sh analytics (network) (HomebrewSupport.swift:479-481). sudo/password output -> "open in Terminal"
  fallback (:399-404). Status auto-clears after 8 s success / 6 s cancel / 20 s failure (HomebrewManager.swift:605-640).
- Linux: PackageKit (apt backend "aptcc", `pkcon backend-details` = apt) SearchNames/Resolve/GetPackages/GetDetails/
  DependsOn/RequiredBy/InstallPackages/RemovePackages(allow_deps, autoremove); snapd REST /v2/find, /v2/snaps;
  Flatpak NOT installed on this machine (no flatpak binary/libflatpak0) -> must be optional.

## app_updates (V/Services/AppUpdates/*)
- Sources packageManager (Homebrew) / appStore (itunes lookup) / onlineCatalog (Sparkle SUFeedURL feeds, GitHub
  latest-mac.yml, formulae.brew.sh/api/cask.json) (AppUpdatesSupport.swift:17-28, 329-341, 440;
  AppUpdateFeedSupport.swift:56-76). Only Homebrew rows update in place; others open the store/app.
- Background check off/daily/weekly (default off), catch-up delay 180 s, stale after 10 min, timer tolerance 60 s,
  wake observer (AppUpdatesSupport.swift:685-734; AppUpdatesService.swift:84-133). New findings arrive ticked;
  notify only about not-yet-announced ids, persisted (AppUpdatesService.swift:238-312). Rules: skip a version or
  exclude an app, JSON keyed by bundle id (AppUpdatesSupport.swift:85-123).
- enUS strings V/Core/AppUpdateStrings.swift:82-129; tr pageTitle "Uygulama güncellemeleri" (:184).
- Linux: Ubuntu already has unattended-upgrades (APT::Periodic Update-Package-Lists 1, Unattended-Upgrade 1),
  update-notifier, update-manager installed; apt-daily(.upgrade).timer active; snapd refresh timer 00:00~24:00/4.
  `pkcon get-updates` ran without auth and returned "There are no updates available at this time."
  `pkcon get-time refresh-cache` -> -1 s (unknown). snap: /v2/find?select=refresh lists pending snap refreshes
  (to verify read-only).

## kill_process (V/Services/KillProcess/*, V/UI/KillProcess/KillProcessView.swift) - beta, not installed by default
- ps -eo pid,ppid,pcpu,rss,comm snapshot; cache fresh 3 s; view timer 3 s only while page open and window key
  (KillProcessView.swift:285-305). Group related (default on) by responsible process; sort cpu desc default.
- Actions: Kill (SIGTERM / NSRunningApplication.terminate), Force Kill (SIGKILL), Kill All "name", Kill Process
  Tree (descendants deepest first, cap 4096), Restart (terminate, wait for termination notification, relaunch, 10 s
  timeout), Copy PID/Path; every destructive one confirmed. Identity = pid + kernel start time; EPERM -> one admin
  prompt for the batch with start-time recheck in the shell command (KillProcessService.swift:220-260).
  Protected: pid<=1, own pid, kernel_task, launchd, WindowServer, loginwindow (KillProcessSupport.swift:63-76).
- NO "not responding" detection in Vorssaint (grep found none). Ubikit catalog text "unresponsive" goes beyond it.
- Strings V/Core/KillProcessStrings.swift:66-95; tr :132-134 "İşlemi Sonlandır".

## port_manager (V/Services/PortManager/*) - not installed by default
- lsof -nP +c0 -iTCP -sTCP:LISTEN -F pcnPT; TCP LISTEN only (no UDP); user-level so only own processes on macOS.
  Rows killable only if pid start time is stable across the listing and Kill Process is installed
  (PortManagerService.swift:119-165). "All interfaces" badge for *, 0.0.0.0, :: (PortManagerSupport.swift:40-47);
  "Open in browser" for TCP (:17-34). Refresh on appear + manual only. Confirmation "Terminate %@?" /
  "This closes port %d by terminating PID %d." Strings V/Core/PortManagerStrings.swift:63 (enUS), :65 (tr).

## Local system facts gathered (read-only)
- PackageKit 1.2.8 (packagekit, packagekit-tools); interfaces in /usr/share/dbus-1/interfaces/
  org.freedesktop.PackageKit(.Transaction).xml. Transaction flag enum order from libpackagekit-glib2 strings:
  none, only-trusted, simulate, only-download, allow-reinstall, just-reinstall, allow-downgrade
  -> bitfield 1<<n: ONLY_TRUSTED=0x2, SIMULATE=0x4, ONLY_DOWNLOAD=0x8.
- polkit org.freedesktop.packagekit.policy (allow_active): package-install auth_admin_keep, package-install-untrusted
  auth_admin, package-remove auth_admin (no keep!), system-update auth_admin_keep, system-sources-refresh yes,
  trigger-offline-update yes, upgrade-system auth_admin. Ubuntu rule /usr/share/polkit-1/rules.d/
  org.freedesktop.packagekit.rules: sudo-group active local users get YES for upgrade-system and
  trigger-offline-update.
- snapd 2.78; /run/snapd.socket srw-rw-rw-; io.snapcraft.snapd.policy: login, manage, manage-interfaces,
  manage-configuration, manage-fde all auth_admin_keep for active. `snap get system refresh` -> access denied for a
  normal user.
- polkitd 124; ss and lsof present; Flatpak absent.
- Ubikit: helper is read-only by charter (Phase 2 spec §9.1); policy data/helper/io.github.furkan.Ubikit.policy has
  only grant-power-readings and grant-disk-health; helper unit has ProtectHome=yes, ProtectProc=invisible,
  CapabilityBoundingSet=CAP_SYS_RAWIO CAP_SYS_ADMIN -> killing other users' processes or deleting /var files would
  need a new, separately designed write helper (like Phase 9 plans for fans).
- Existing reuse: desktop/packagekit.rs (CreateTransaction -> SetHints interactive=true + locale -> InstallFiles,
  WAITING_FOR_AUTH status 31, error names), features/package_installer.rs, AppImages in ~/Applications with
  ~/.local/share/applications/ubikit-appimage-*.desktop and ~/.local/share/icons/ubikit-appimage/
  (appimage_install.rs:441-512) -> uninstaller can remove these exactly; ubikit-core/src/monitor/procs.rs:141-195
  groups pids into apps by app-*.scope / snap.*.scope cgroups (reuse for kill_process grouping);
  desktop/trash.rs (gio trash:///). command_bar is not being built (Phase 6 decision 2026-10-28), so Vorssaint's
  command-bar integrations for uninstaller/kill_process drop.

# Dirt Town world sync: design

Status: design approved on 2026-12-13 with mock-up v2 (`results/mockup/proto2.html`), nothing built. Research behind it: `results/save-sync-proposal.report.md` (how the game stores worlds) and `results/save-sync-design.report.md` rev 1–3 (choices and sources).

## Purpose

In Dirt Town multiplayer only the host keeps the world. A companion app lets a group of friends (a **crew**) share their worlds: whoever played last uploads the world, and every other member's PC holds the newest copy when they next start the game, so anyone can host and continue it.

## Decisions

| Topic | Decision |
|---|---|
| Where worlds live | Chosen by the crew's creator: their own Cloudflare Worker, or their OneDrive, Dropbox or Google Drive. No central service, no peer-to-peer path. |
| Accounts | Only the creator has one (Cloudflare, Microsoft, Dropbox or Google). Members only open the invite. |
| Invite | A link with a join code (secret in the part after `#`). With a crew Worker, joining gives each PC its own key: renewing the link stops only the link, and a single member can be removed. With a cloud drive the link carries the creator's folder access, so renewing means everyone joins again. |
| Managers | The creator manages the crew (remove members, renew the link) and can make other members managers; any manager can hand the role on, so a crew survives losing one PC. |
| Storage choice | Cloudflare marked recommended; each drive says "Removing a member means everyone joins again." No extra confirmation step. |
| Crew size | No limit. The game limits how many play one session; the app does not enforce it. Several worlds can be played at the same time by different members. |
| Writing | Append-only: files are written once or by a single device; nothing is overwritten by two writers. |
| Cloudflare storage | Durable Objects with SQLite (free plan, no payment card); saves stored in 2 MB pieces. |
| Cloudflare setup | Inside the app: the creator pastes a Cloudflare API token; the app uploads the Worker. |
| Drive access | The creator's access, limited to the app's own folder, is handed on in the invite. |
| Drives | OneDrive, Dropbox, Google Drive. |
| App | Rust + Tauri 2, web UI (Svelte + TypeScript) in WebView2. Look: neutral Fluent in mock-up v2; the owner prefers a construction look with the same layout (`results/mockup-site/`), to be decided when that mock-up is done. The look is kept apart from layout and behaviour so it can be swapped. |
| Languages | English and German from the first version; the app follows the system language, with a setting (System / English / Deutsch); texts in one table per language. Hints use the game's own words and formats in the player's game language, read from the game's own setting (`language` in `settings.machine.toml`; Steam's install record says "english" for a German game). The German "Laden" list shows rows like "VOR 11 H · 5 MB · 1 h 22 min" (whole MB, "< 1 MB" for small saves; "GERADE EBEN" for just now), so the hint uses the same. |
| Name | Working title "Dirt Town Sync"; ask the game's developer before publishing under the game's name. |
| Devices | Windows PCs, Linux desktops, Steam Deck (desktop mode and Game Mode). |
| Privacy | HTTPS and per-device keys (crew Worker) or the creator's folder access (drives); no extra encryption. Saves hold no personal data. |
| Distribution | Unsigned installer on GitHub Releases; self-update afterwards. |
| Game and mods | Each member's game build, data stamp and mods (with fingerprints) are published to the crew and recorded with every world version; the app warns about differences and links to Steam or the Workshop, never installs. |
| Game changes | None. The app reads the game's log and save files and writes save files only while it is safe (below). |

Rejected, with reasons: peer to peer (an update cannot reach a friend after its sender went offline); Steam Cloud or Workshop (per account only, or the app would have to run under the game's app ID); an in-game mod (the Luau API has no file or network access); a central service run by us (operator cost and duty for every crew); R2 (payment method needed); the Deploy to Cloudflare button (needs a GitHub or GitLab account).

## What the app relies on in the game

Dirt Town 0.2.0 (Steam app 5275590). Per Steam account: `%APPDATA%\Dirt Town\<account id>\`.

- **Saves:** `saves\<site>.save`, `<site>.2.save`, … one file per game. Header: `DIGSAVEG`, format version (u32, 39 today), ground stamp (8 bytes), site recipe path (u32 length + text), tick (u32), material table; the body is compressed and stays opaque.
- **Log:** `dirttown.log` (this run), `dirttown.prev.log`, `log\run.<date>-<time>.<pid>.log`. Lines used:
  - `Dirt Town 0.2.0 (<build>)` — game build, first line;
  - `save: loaded at tick N … from <path>` — a world was opened;
  - `save: wrote <path> at tick N` — a save was written (autosave every 18 000 ticks = 5 min, and on leaving);
  - `net: hosting on Steam`, `net: left the session`, `main menu`, `quit:`.
  The wording may change between builds; the app also watches `saves\` for changes and treats the log as a hint.
- **Rules the game enforces:** all players need the same build and mods; a save belongs to a site and its ground stamp; a newer build converts older saves (original kept under `backup\kept`), an older build cannot read newer ones.
- **No world ID:** all games on one site share the ground stamp; slot names are local to each PC.

## Parts

```
┌─────────────────────────── companion app (one process) ───────────────────────────┐
│ UI (Svelte, WebView2)   tray · main window · notifications · invite handler         │
│────────────────────────────────── Tauri commands / events ─────────────────────────│
│ game     log tail · saves watcher · header reader · game running? (dirttown.exe)    │
│ slots    world ID ↔ local slot file · free-slot choice · game backups · restore     │
│ sync     upload · download · baton · forks · pruning                                │
│ store    one interface, four adapters: Cloudflare · OneDrive · Dropbox · Google     │
└───────────────────────────────────────────────────────────────────────────────────┘
```

Rust workspace: `core` (game, slots, sync, store interface; no UI and no Windows-only code), `stores` (the four adapters), `worker` (the crew Worker's TypeScript, shipped inside the app), `app` (Tauri shell and `ui/`).

Tauri plugins: tray, autostart, deep-link (`dirttown-sync://`), single-instance, updater (its own signing key, free), notification. Credentials (Cloudflare token, drive access) in the system's store through the `keyring` crate: Windows Credential Manager, and the Secret Service (KWallet or GNOME Keyring) on Linux.

`core` also builds as a headless background program (`dirttown-sync --daemon`) for Linux and the Steam Deck; the window talks to it when it runs.

## Linux and Steam Deck

Dirt Town is a Windows game; on Linux and the Deck it runs through Proton, and its files live in Proton's prefix:
`<Steam library>/steamapps/compatdata/5275590/pfx/drive_c/users/steamuser/AppData/Roaming/Dirt Town/<account id>/`.
The app finds the library from Steam's `libraryfolders.vdf`: the usual `~/.local/share/Steam`, Flatpak Steam (`~/.var/app/com.valvesoftware.Steam/…`) and libraries on an SD card or second drive. The game runs as the process `dirttown.exe` under Proton, which the app detects the same way as on Windows.

| | Windows | Linux desktop | Steam Deck desktop mode | Steam Deck Game Mode |
|---|---|---|---|---|
| Sync | app in the tray | app in the tray | background service | background service |
| Starts | with Windows (autostart) | at login (autostart) | systemd user service | systemd user service |
| Window | from the tray | from the tray | from the tray | added to Steam as a non-Steam game |
| Input | mouse, keyboard | mouse, keyboard | touch, trackpads | controller and touch |
| Web engine | WebView2 | WebKitGTK | WebKitGTK | WebKitGTK |
| Package | installer (.exe) | AppImage | AppImage in the home folder | same |

- **Game Mode:** there is no tray and no desktop notification. Sync runs as a systemd user service, which the app installs on first start, so worlds arrive while you play other games. News ("Anna updated Flower Hill") shows in the window; whether it can reach Steam's own notifications is to be checked.
- **Controller:** every screen works with D-pad, A, B and the shoulder buttons, with a visible focus ring. Steam maps the controller to keys for a non-Steam game; the app ships a matching controller layout.
- **Layout:** the Deck's 1280×800 screen at a larger text size, targets at least 44 px for touch. The same layout adapts down to a narrow window on a PC.
- **Invites on the Deck:** a link opened from Steam chat in Game Mode opens Steam's own browser, which cannot start other apps. The invite therefore also works by pasting: the app has a "Paste invite" field on every system.
- **Two devices, one Steam account** (a PC and a Deck): Steam Cloud already copies `saves\` between them. The app recognises a slot by the hash of its content, so a world that arrives through Steam Cloud and through the crew is the same world, not two.
- **Package:** AppImage, because SteamOS's system folders are read-only and an AppImage runs from the home folder. A Flatpak (installable from the Deck's Discover store) needs permission to read Steam's folders; it can follow later.
- **To check on a real Deck:** WebKitGTK rendering and speed, the link handler (`dirttown-sync://`) from an AppImage, the systemd user service surviving SteamOS updates.

## Crew storage

### Contract

Every adapter offers five operations on paths inside the crew folder: **list** (by prefix), **read**, **write new** (fails if the path exists), **write own** (a file only this device ever writes), **delete**. Nothing else is needed.

### Layout

```
crew.json                                   name, created, layout version            write once (creator)
members/<device>.json                       Steam name, app version, game, mods, last seen  own device only
worlds/<world>/world.json                   site path, display name, created by      write once
worlds/<world>/v/<tick>-<device>-<h8>.json  version: parent, sha256, size, tick,     write once
                                            game build, data stamp, mods, save format, uploaded at
worlds/<world>/blobs/<sha256>.save          the save file                            write once
worlds/<world>/choice/<time>-<device>.json  fork resolved: the chosen version        write once
batons/<device>.json                        world held, since, renewed at            own device only
```

Every file is either written once or written by a single device, so two PCs never write the same file.

- **Newest version:** among versions that no other version names as parent, the one with the highest tick.
- **Fork:** more than one such version. Anyone in the crew may choose and the first choice counts; it is written as `choice/…`. The other version stays available as a named copy and can be chosen later, which writes a new `choice/…`.
- **Baton:** a device holds a world while its `batons/<device>.json` names it and was renewed within 10 minutes (renewed every minute while the game has the world open). If two claim the same world, the earlier `since` wins; the other sees "Anna is already playing" within a minute. The baton warns; it cannot stop anyone from playing.
- **Take over:** when the holder's app has not renewed for 2 minutes (crash, power cut, lost connection), the others see "Anna's PC stopped responding 3 min ago" with **Take over**, which asks for confirmation and then claims the world at once; after 10 minutes the claim lapses on its own. If Anna's PC comes back and uploads what it played meanwhile, that becomes a second version of the world and the crew chooses (fork, above). Nothing is ever blocked for good.
- **Why not a hard lock:** the app cannot stop the game from loading a save it already has, and a lock that hid saves would itself be stuck when the holder's PC dies. The lock warns; forks catch what it misses.
- **Clocks:** "stopped responding" and the 10-minute lapse are judged by the storage's own file times (the Worker's clock, the drive's modified times), not by each PC's clock.
- **Pruning:** versions beyond the newest 5 per world, and blobs no remaining version names, may be deleted by any member.

### Crew Worker (Cloudflare)

One Worker per crew in the creator's Cloudflare account, one SQLite-backed Durable Object holding the files (`path`, `piece`, `data` ≤ 2 MB). Joining: the app sends the join code from the invite once; the Worker answers with a key for that PC and stores only its hash with the member's name. Every later request carries that key (`Authorization: Bearer <device key>`). Renewing the invite replaces the join code and leaves existing keys working; removing a member deletes their key and renews the join code, so the old link doesn't bring them back. A device ID is bound to its key: joining again needs that key and keeps it. Managers' keys carry the right to both; the creator's app starts as the only manager and can grant or hand on that right. It accepts at most 200 MB per file, sent in 4 MB parts (20 MB in one request, as before version 3), and only `.save` blobs that start with `DIGSAVEG`.

Setup inside the creator's app: sign up at Cloudflare (e-mail) → open the token page (link with the rights pre-filled, if Cloudflare supports it) → paste the token → the app uploads the Worker, enables its `workers.dev` address, stores a one-time setup secret and the fingerprint (hash) of the join code, never the code itself, so the link can be renewed without redeploying → shows the invite. The token stays on the creator's PC for later Worker updates.

### Drives

Each adapter uses the provider's app-folder access only: OneDrive `Files.ReadWrite.AppFolder`, Dropbox "App folder", Google `drive.file`. The creator signs in once in the app; the invite carries the access needed to reach that folder. "Write new" and "write own" need no conditional writes, so all three providers behave the same. The app is registered with each provider by its publisher.

## Invite

`https://<project site>/join#<kind>.<address>.<secret>` — a static page (GitHub Pages) that offers the download and opens `dirttown-sync://join#…` when the app is installed. The part after `#` never reaches a web server. An https link is needed because Discord and Steam chat make only http(s) links clickable. Renewing the link: with a crew Worker, only the join code changes and members keep working; with a cloud drive, the creator's app renews the folder access and every member opens the new link.

## When the app writes into `saves\`

New slots get the lowest free number, the same rule the game uses for "Neu" (`<site>.save`, then `.2`, `.3`, …; tested: with `.2`, `.3` and `.7` present, a new game took `.4`). Writes go only into slots the app created, and only while Dirt Town is not running, or while it is in the main menu and that slot is not loaded (to be confirmed by test 3). It never overwrites a slot it did not create. Before placing a world it checks: game build equal or older than this PC's, save format readable, site present.

## Keeping every save

Players lose track of worlds: "Neu" starts a new game in a new slot, and "Fortsetzen" then opens that newest one, so an earlier world seems gone although it is still under "Laden". The app keeps worlds findable and recoverable, with or without a crew, without keeping copies of its own:

- **The game's backups are the history.** The first time the game writes a slot after loading it, it moves the previous file to `backup\` (`<slot>-<date>-<time>.save`), so there is one version per play session. The game's menu does not show them; the app lists them under each world, with date, play time and size read from the file.
- **Restore:** "Play this version again" copies the chosen backup into a new slot (lowest free number), where it appears under "Laden". Nothing in `saves\` or `backup\` is overwritten or deleted.
- **Shared worlds** additionally keep their last 5 versions in the crew's storage.
- **Deleted in the game:** a world whose save is gone from `saves\` (more than 30 s, or already at the first scan after the app was closed) stays in the list, marked "deleted in the game", with its name, last-played facts and earlier versions; "Play this version again" works as before. A shared world is not placed again until a newer version arrives, and says so. If the same save comes back, the world is normal again; a different save under the same file name is a new world. "Remove from list" (asks first) takes it off this PC's list only: the game's backups and the crew's storage stay as they are, and a shared world stops being shared here.
- **After "Neu":** the app notices the new slot and shows "New Flower Hill game started. Your earlier world 'with Anna' is still under Laden".
- **Not known:** whether and when the game prunes `backup\`. If it turns out to delete versions players need, the app can start keeping its own copies (decided against for now: about 10 MB per copy).

## Same game and mods across the crew

The game refuses a join when the players' game data or mods differ ("their mods differ from yours"), and a save played without one of its mods leaves those machines out for that session while keeping their records for the next save. Nothing is lost, but the crew finds out only when someone tries to join or host. The app shows it beforehand.

**What each member's app reads and publishes** in `members/<device>.json`, at start and whenever it changes:

| Value | Source | Notes |
|---|---|---|
| Game version | log, first line: `Dirt Town 0.2.0 (5c25db8fe242)` | updates when the game starts |
| Steam build | `steamapps/appmanifest_5275590.acf`: `buildid`, `TargetBuildID`, branch (`BetaKey`, none = public) | readable with the game closed; `TargetBuildID` ≠ `buildid` means an update is waiting |
| Data stamp | log: `data stamp: 84379b9ca23f615b` | the value the game compares on join; logged only when the player hosts, so known after their first hosted session on a build |
| Mods | each folder in `mods\` and each Workshop item: mod id (`mod.toml`), a fingerprint of its files, Workshop item and its update time | mods carry no version number (the game's texts name id, items and mod format only), so the fingerprint stands for the version |

**Each version of a world** records the same values for the player who wrote it.

**What the app shows:**
- **Crew status:** "Ready to play together" when every member seen in the last 14 days has the same game build and the same mods. Otherwise one line per difference: "Anna: game update waiting in Steam", "Ben: no *Big Excavator*", "Ben: different version of *Road Kit*". The data stamp decides when known; the Steam build when not.
- **Before hosting a crew world:** a warning if this PC lacks a mod the world was last played with, has a different version of it, or has an older game build than the one that wrote the world (that save will not load).
- **Links instead of installs:** the Workshop page of a missing mod, Steam's library page for a waiting update. The app never installs or updates mods or the game.

A fingerprint can differ where the game sees no difference (a changed readme in a mod folder, say). The warning names the mod and leaves the judgement to the players.

## Several worlds on one site

The game already handles this. The site list in the main menu has one row per site, showing when its newest save was written. "Fortsetzen" opens that newest save; "Neu" starts a new game in a new slot; **"Laden" lists every save of the site** (saved how long ago, size, play time) and can load, host or delete each one. A slot the app places in `saves\` appears in that list without restarting the game (tests on 2026-12-13).

So the app moves no files to switch worlds. What it adds:
- **Names:** the game's list shows only times and sizes, so two saves of one site look alike. The app shows each world by name ("Flower Hill – sand pit with Anna") together with the time and play time the game's list shows for it, so you can find it there.
- **A pointer after "Neu":** when a new slot appears, the app says that the earlier world is still under "Laden".
- The release build takes no command-line option to open a save (`--version`, `+connect` and `+connect_lobby` only), so the app cannot start the game straight into a world.

## Flows

1. **Create a crew:** choose storage → set it up → name the crew → invite link.
2. **Join:** open the link → the app starts (or the page offers the download) → joins → downloads every shared world into free slots.
3. **Share a world:** pick a save → "Share with crew" → world ID, first version uploaded. Option: share every new game automatically.
4. **Play:** `save: loaded` → take the baton → each `save: wrote` → upload a version → `net: left the session` → last upload, release the baton.
5. **Catch up:** on start and every 5 minutes → list → download newer versions → place them when safe.
6. **Fork:** shown to the crew → choose → the other kept as a copy.

## UI

On Linux and the Deck the same screens, with the Deck layout and controller input above. On Windows, a Windows 11 look in web technology: font stack `"Segoe UI Variable", "Segoe UI", system-ui`; Fluent UI System Icons (MIT); light and dark following Windows; Mica backdrop through Tauri's window effects; keyboard focus visible everywhere. Layout adapts from a narrow snapped window (~500 px) to full screen. Screens: crews and their worlds, world detail with history, "who is playing", create crew (storage choice and Cloudflare/drive setup), join, fork choice, settings. To be settled with a clickable mock-up before the specification.

## To verify before the specification

In the game (`results/ingame-tests.report.md`): tests 1–5 passed on 2026-12-13; 6 was dropped. **Not tested, assumed:** a save loads on another Steam account (7; the files contain no account number, but no friend has tried it) and whose credits and machines apply when a friend hosts your world (8; unknown). Test 7 must pass before anyone else relies on the app; the first crew test with two accounts covers it.

Who played together ("Anna, with Ben and Chris"): the host's log names only player numbers ("net: player 1 joined") but records the Steam lobby (`steam: lobby 109775243000000042 created`). If a joiner's log records the lobby it joined, each app reports its lobby and the crew can match them. To check in the first crew session with a second PC; until then the app shows only who hosted.

Outside the game:
- Cloudflare's token page accepts rights pre-filled from a link.
- Durable Objects free-plan limits as they stand at build time (5 GB per account, 2 MB per value).
- Google's review requirements for `drive.file` in an app used by the public.
- Microsoft refresh-token lifetime and rotation for a public client used from several PCs.
- Whether each provider's terms permit handing app-folder access to others.

## Reports and the app log

Decided 2026-12-14, modelled on the owner's Shturmap.

- **App log.** `dirttown-sync.log` in the app data folder, info level (start, crew checks when their summary changes, game start and loads, transfers, placements, errors), about 1 MB with one previous file (`dirttown-sync.prev.log`). `dts_core::applog` masks every line when it is written and again when it is read for a report: the Windows user folder → `%USERPROFILE%` (also any `X:\Users\<name>`, and the Windows user name as a folder elsewhere); Steam account numbers and SteamID64s → `<account>`; device, world and crew IDs (26 Crockford characters) and other 15+ digit numbers (lobbies) → `<id>`; `*.workers.dev` hosts → `<crew-host>`; an invite link's part after `#` and `Bearer` values → `<secret>`, and any run of 32+ token characters (Cloudflare tokens and account IDs, keys, hashes) → `<secret>`; Steam names and world names the players gave, as the app learns them → `<name>`, `<world>`. Invite codes, device keys, setup secrets and Cloudflare tokens are never logged; the masking is the second line of defence.
- **One way to report**, from the app: Settings → Reports → "Report…", or the tray's "Report a problem or idea…". Problem or idea, the text (required, at most 4,000 characters), an optional contact (email or name, at most 120), "Include diagnostics" (on), with the diagnostics shown in full before sending: versions, Windows, game found/version/Steam build/language, crew count and storage kinds, world counts, settings, the masked log's last 200 lines. Send shows the report ID (8 letters and digits); a failure says why, keeps the text and offers "Copy diagnostics". GitHub Issues stay open beside it (the README says so).
- **Crash reports.** A Rust panic (panic hook) or an uncaught error in the window (`error`, `unhandledrejection`, forwarded to Rust) is written at once as a masked crash record in `<data>\crashes` (message, location, frames, the log's last 50 lines; the same one once a session, three a session at most; kept 30 days, 20 at most). Settings → Crash reports: *Ask after a crash* (default: the next start shows the record with Send / Don't send; closing asks again next time), *Always send* (sent at start), *Never* (kept on the PC).
- **How it goes out.** Sentry (Functional Software, Inc.), EU data region, without the Sentry SDK: `app/src-tauri/src/sentry.rs` builds the envelope (user feedback with `diagnostics.txt`; an event with the exception, frames and `log.txt`) and posts it with reqwest. No machine name, installation ID, breadcrumbs, sessions or tracing; `sdk.settings.infer_ip: "never"` and `user.ip_address: null`; release `dirttown-sync@<version>`; tags kind, report ID, build kind. Only `https://*.sentry.io` DSNs are accepted, or `http://127.0.0.1` for tests (`FakeSentry` in the tests; nothing is ever sent to the real project from a test).
- **Where to.** The DSN is compiled in by `build.rs` from `DTS_SENTRY_DSN` or the untracked `eng/sentry.dsn`, never committed or printed. `eng/release.sh` refuses a release without it (or outside `*.de.sentry.io`), and checks that it reached the exe. A build without one greys the report item ("Reporting isn't set up in this build…") and keeps crash records on the PC; the mock backend never sends.
- **No path of the build PC in the exe.** Rust embeds dependency source paths (`%USERPROFILE%\.cargo\registry\…`) for panic locations; 0.1.6's exe held them. `eng/release.sh` remaps the user folder, cargo's folder and the repository (`--remap-path-prefix`), cuts the user folder off the C file names `aws-lc-sys` puts in its assertions (MSVC `/d1trimfile:` in `CFLAGS`), names the PDB without its folder, and refuses an exe that still holds the user folder (UTF-8 or UTF-16). Scanned on 2026-12-14 with those flags: neither the user folder nor the user name in the exe, in either encoding.
- **Said honestly.** `PRIVACY.md` (bundled into the window, opened from Settings and the report dialog), the README and the website: "Nothing is sent to the maintainer unless you send a report or allow crash reports." The privacy text is in English only for now; the German window says so.
- **To do in the Sentry project (owner):** EU region; "Prevent Storing of IP Addresses" on; an Advanced Data Scrubbing rule [Remove] [Anything] from `$user.geo.**`; data retention at most 90 days.

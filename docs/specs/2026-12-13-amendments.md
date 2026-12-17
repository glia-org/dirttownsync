# Amendments to the specification (2026-12-13)

These override `docs/specs/2026-12-13-world-sync.md` where they differ. `docs/design.md` stays the record of decisions.

## Scope of v0.1 (tonight)

Build: T1 game reader, T2 local state and slots, T3 crew Worker + Cloudflare adapter + setup inside the app, T5 sync engine, T6 app shell (window, tray, single instance, EN/DE tables, language setting; deep link if cheap), T7 screens in the construction look. Plus a **folder store** (`StoreKind::Folder`): a crew in a local or shared folder, for development and the two-instances test.

Not in v0.1: drive adapters (T4), Linux/Steam Deck (T8), installer and self-update (T9), the invite web page (joining is by pasting the link), autostart (added in 0.1.6: off by default, starts in the tray), notifications outside the window (bars inside the window are enough).

A second instance on one PC (for testing) runs with the environment variable `DTS_DATA_DIR` pointing to its own app data folder and `DTS_GAME_DIR` pointing to a copy of a game account folder; single-instance locking is keyed on the data folder.

## Shared contract

`crates/api` (`dts-api`): `Store`, `Backend`, `AppState` and the view types, `EventSink`. Do not change it without saying so in your report; additions are fine if the other parts keep compiling.

## Decisions after the spec

- **Look:** the construction look, *All in*, v2: `results/mockup-site/proto2.html`, sources `results/mockup-site/src-v2/` (`b2-site.css` holds the look). It replaces §14's Fluent tokens. Layout, sizes, order and texts stay those of the spec/proto2.1. Materials: everything, **including the clipboard** for the world details as in the look study's first version (changed on 2026-12-13 from "all but the clipboard"). Status colours: the look study's site colours (filled safety orange for waiting and stopped responding, earth brown for receiving, violet playing, green up to date, red two versions, concrete grey only on this PC).
- **Stamps:** short stamp text ("UP TO DATE", "ARRIVING", "SENDING", "IN USE", "STOPPED RESPONDING", "ONLY ON THIS PC", "TWO VERSIONS", German equivalents), the detail ("from Ben · arrives when the game closes") in normal text in the row.
- **Logo:** not one of the four logo concepts. Use the simple icon from the earlier mock-ups (a landscape/hill glyph, as in `results/mockup/proto2.1.html`'s title bar) on a dark tile, in machine yellow. Placeholder quality is fine for v0.1.
- **Invite link:** only managers see and copy it (spec §7 said every member).
- **Managers:** a manager can make another member a manager and can step down while at least one other manager remains; the last manager cannot be removed or step down.
- **Renaming:** `worlds/<world>/name/<time>-<device>.json`, newest wins (as in the spec).
- **Worker setup secret:** as in the spec (only the join code's hash and a one-time setup secret in the Worker).
- **Mod / game-version warning:** when the game starts (process seen) for every shared world with a difference, and again when such a world is loaded.
- **Differences reference:** the game version is compared with the newest version any member has; mods with what most members (seen in the last 14 days) have, ties to this PC.
- **Language:** the app follows the system language by default; Settings has a choice System / English / Deutsch (`Settings.language`).
- **Clocks:** "stopped responding" (2 min) and the lapse (10 min) are judged by the storage's clock: `Entry.written_at` of `batons/<device>.json` against `Store::now()`. Never by a PC's own clock.
- **Hosted or local:** a world is claimed on every load, hosted or local (`save: loaded`); `net: hosting on Steam` before the load marks the session as hosted.
- **Game row:** the game's own words and format in the game's language (German: `GERADE EBEN`, `VOR 52 MIN`, `VOR 11 H`, `VOR 3 TAGEN`, `GESTERN`; sizes in whole MB, `< 1 MB` below 1 MB; play time `1 h 22 min`). Days-old wording is an assumption (spec §13).

## Build environment (Windows PC, from WSL)

- Rust (stable, MSVC) as `cargo.exe` from the Windows user's `.cargo\bin`; run it from a folder under `/mnt/c`. Use your own target folder: ``WSLENV=CARGO_TARGET_DIR CARGO_TARGET_DIR='<repo>\target-<part>'`` so parallel builds do not wait on each other.
- Node 26 / npm 11 on Windows: `cmd.exe /c "npm …"` from a folder under `/mnt/c`.
- Real game data (read only, never write): `%APPDATA%\Dirt Town\<account id>\` (`saves/`, `backup/`, `log/`, `settings.machine.toml`, `mods/`), log `%APPDATA%\Dirt Town\dirttown.log`, Steam manifest `steamapps\appmanifest_5275590.acf` in the Steam folder; the real-folder tests run when `DTS_REAL_GAME_DIR` names the account folder. Copy what tests need into the crate's test fixtures (save headers only: the first 4 KB of a save is enough for header tests; do not copy whole saves into the repository).
- Before starting any Windows program other than cargo, node/npm and Edge, check that Escape from Tarkov is not running (`tasklist.exe /FI "IMAGENAME eq EscapeFromTarkov.exe"`); never touch its process or files.
- No git commits (no git identity is configured yet). Do not change files outside your part, except adding yourself to nothing: the workspace `Cargo.toml` already lists all members.

## Settled during the build (v0.1)

- **Invite link form:** `dirttown-sync://join/cf/<workers.dev host>#<join code>` and `dirttown-sync://join/folder?path=<urlencoded>#<code>` (spec §7's base64 form is dropped). The later invite web page wraps these.
- **Worker name:** `dts-crew-<8 random>`.
- **Invite link for other managers:** the Worker keeps the current code sealed with the key of the manager who made it, so only that manager can show it again; any other manager sees "Make a new link" (members stay connected).
- **Several Cloudflare accounts:** setup uses the first account the token can see.
- **Token permissions:** Account · Workers Scripts · Edit and Account · Account Settings · Read; pre-filled token page in `worker/README.md`.
- **Setup error codes** come back as `ActionError::Other("cloudflare_bad_token" | "cloudflare_missing_permission:<name>" | "cloudflare_not_answering" | "cloudflare_api:<detail>")` or `Store(Network)`; the window turns them into text.
- **Placing on a PC that never played the site:** allowed. The game's own sites ship with every install. Open point: a world on an editor or Workshop site should only be placed where that site exists (record the site's origin in `world.json`).
- **Test instances:** a copy started with `DTS_DATA_DIR` also gets its own WebView2 data folder (`<data>\webview`).
- **Saves up to 200 MB (Worker version 3, app 0.1.9):** a save larger than one 4 MB part travels in parts: `POST /v1/upload` (path, mode, size, the sha256 of each part), `PUT /v1/upload/<id>/<n>` per part with its sha256 in `X-Sha256` (stored only when the bytes match; each tried again on its own after a network failure), `POST /v1/upload/<id>/commit`, which checks that every part is there and makes the file visible with the `write_new` rule in one step by linking the staged pieces (`meta.content`; no copy and no whole-file hash in the Worker, so a save needs its own size free, not twice it, and a 200 MB save writes about 456 rows instead of 1,056); the receiving app checks the whole file's sha256 (the blob's name) before placing or restoring it; uploads not continued for an hour are dropped by an alarm. Downloads ask `GET /v1/file?path=…&part=<n>`. The single-request `PUT`/`GET /v1/file` of version 2 stays for files up to 20 MB, so 0.1.8 members keep sending and receiving small saves; a save over 20 MB reaches a 0.1.8 member as "can't be added yet" until they update. The folder store takes 200 MB too. Until the creator's app has updated the Worker, a 0.1.9 app sends single requests and shows a larger save as **Too large** ("the crew's storage needs an update"). The same Durable Object class and binding stay; the new tables come from `CREATE TABLE IF NOT EXISTS`, so no migration.
- **A save that could not be sent is shown and tried again:** `WorldState::TooLarge { limit_mib, needs_storage_update, updater }` (checked against the storage's limit every `send_retry`, at once after the creator's app updated the Worker), `StorageFull { retry_at }` (`StoreError::StorageFull`, the Worker's `507 storage_full`; tried again after `send_retry_long`, 10 min, doubling up to 80 min: each try of a large save writes and drops its parts, and Cloudflare's free plan allows 100,000 rows written per day) and `SendFailed { problem, retry_at }` for anything else (1 min, doubling up to 10 min; "Try now" is `Backend::send_now`). Replaces 0.1.6's "not sent again until the save changes". Each new reason is logged once per save.
- **Deleted in the game:** private worlds are no longer dropped 30 s after their slot file disappears (`Timings::gone`); `WorldState::DeletedInGame` marks any world whose slot file is gone (private after `gone` or at the first scan; shared when the crew's newest version is not placed again). The world keeps its backups as versions (`gone_slots`, also set when another save takes the file name or a restore/placement reuses it). `Backend::remove_world` only works on such worlds, never touches backups or crew storage, and keeps a hidden record (`removed`) of a shared world so the crew's copy does not arrive again on this PC.
- **Crew storage for managers (app 0.1.9):** `GET /v1/usage` (managers only) answers the bytes of every stored file and unfinished upload and the worlds that take the most (every stored version, from `meta`). Managers' apps ask every `Timings::storage_every` (5 min) and show `CrewView::storage` on the Crew page: "350 MB of 1 GB used" with a bar, the three biggest worlds ("incl. earlier versions"), and from 80 % a warning that the storage is nearly full. The limit is `STORAGE_LIMIT` in `crates/store-cloudflare` (1 GB: Cloudflare's pages give 1 GB and 10 GB per Durable Object on the free plan; we plan with 1 GB). Folder crews and members get `None`.
- **A failed storage update is shown to the creator:** `CrewView::storage_update_failed` carries why the creator's app couldn't update the crew's Worker; the Crew page says so with the reason and "Try now" (`Backend::retry_storage_update`); otherwise the app tries again every `upgrade_retry` (1 h).

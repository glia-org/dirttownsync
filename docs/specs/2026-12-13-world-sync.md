# Dirt Town Sync: specification

Date: 2026-12-13. Decisions and their reasons: `docs/design.md` (the record; this spec follows it and does not repeat its reasons). Visual reference: `results/mockup/proto2.1.html`, opened with `?show=<state>` and the flags in §10.1, for layout, sizes, order, texts and behaviour; colours and other visual style are tokens (§14). Where this spec and the prototype differ, this spec wins. Where this spec and `docs/design.md` differ, the design wins and the spec is corrected.

Words used here: **world** = one game the crew tracks (several saves over time); **slot** = one file `saves\<site>[.<n>].save` on one PC; **version** = one uploaded state of a world; **head** = a version no other version names as parent; **claim** = the file that says a device has a world open (the design's "baton"; never shown to players).

## 1. Parts and build order

Workspace and process layout as in `docs/design.md` → Parts. Crates: `core` (game, slots, sync, store trait; no UI, no Windows-only code), `stores` (four adapters), `worker` (TypeScript of the crew Worker, embedded in the app as a string at build time), `app` (Tauri 2 shell, Svelte + TypeScript UI in `app/ui`). `core` builds a second binary target `dirttown-sync --daemon` for Linux and the Steam Deck.

Build tasks, in order. Each task is done when its tests pass and, for UI tasks, when the listed prototype states match the app side by side (screenshots of both, differences listed):

| # | Task | Done when |
|---|---|---|
| T1 | Game reader: paths, account, log tail, save header, backups, language, Steam build, mods (§4) | unit tests on sample files and log lines; reads a real `%APPDATA%\Dirt Town\<id>\` read-only |
| T2 | Local state and slots: device ID, world index, slot rules, restore, new-game detection (§3, §6.6–6.8) | tests for free-slot choice (with `.2`, `.3`, `.7` present the next is `.4`), restore never overwrites, new-game detection |
| T3 | Store trait and crew Worker with its Cloudflare adapter and setup (§5.1–5.3) | Worker tests (Miniflare): join, keys, managers, files, limits; adapter contract tests (§5.1) |
| T4 | Drive adapters: OneDrive, Dropbox, Google (§5.4) | the same contract tests against each provider's test account |
| T5 | Sync engine: upload, catch up, place, versions, forks, claims, take over, pruning, crew readiness (§6) | simulation tests with two and three devices on an in-memory store, including clock offsets of ±2 min |
| T6 | App shell: tray, window, single instance, deep link, notifications, autostart, i18n tables, updater (§8, §9) | starts from tray, opens `dirttown-sync://join#…`, texts switch EN/DE |
| T7 | Screens (§10), one sub-task per screen | each screen's states in §10 match the prototype in EN and DE, light and dark, 1366×768, narrow 500 px, 150 % text |
| T8 | Linux and Steam Deck: daemon, systemd user unit, Proton paths, controller layout, Game Mode window (§11) | runs on SteamOS desktop and Game Mode; Deck states in §10 match `frame=deck` |
| T9 | Packaging: Windows installer, AppImage, GitHub Releases, self-update (§9.4) | update from one release to the next on both systems |

## 2. Identifiers and formats

- **device ID:** 26 characters, Crockford base32 of 16 random bytes, made at the first start, never changes (`device.json`).
- **world ID:** 26 characters, Crockford base32 of 16 random bytes.
- **times:** in files RFC 3339 UTC with seconds (`2026-12-13T11:20:05Z`); in file names the basic form `20261213T112005Z`.
- **tick:** the game's tick count from the save header (u32). 60 ticks = 1 second of play (18 000 ticks = 5 min). **Play time** = tick ÷ 60 seconds.
- **sha256:** lower-case hex of the save file's bytes; **h8** = its first 8 characters.
- **Play time text:** `<h> h <mm> min` when at least one hour (`1 h 22 min`, `10 h 04 min`), else `<m> min` (`0 min`, `6 min`); the same in both languages; spaces are non-breaking.

## 3. Local state on each PC

App data folder: Windows `%APPDATA%\Dirt Town Sync\`; Linux and Deck `$XDG_DATA_HOME/dirttown-sync/` (default `~/.local/share/dirttown-sync/`). All files JSON, UTF-8, written by write-to-temp then rename.

| File | Fields (type) |
|---|---|
| `device.json` | `device` (string, device ID), `created_at` (time) |
| `settings.json` | `start_with_system` (bool, default true), `share_new_automatically` (bool, default false), `background_service` (bool, default true; Linux and Deck only), `game_folder_override` (string or null) |
| `worlds.json` | array of local worlds: `world` (world ID), `crew` (crew ID or null), `site` (string, slot stem, e.g. `flower_hill`), `slot` (file name or null), `slot_created_by_app` (bool), `name` (string or null), `name_is_suggested` (bool), `started_at` (time), `last_sha256` (string), `last_version` (crew path or null), `copy_of` (head path or null), `superseded_slots` (array of file names) |
| `crews/<crew ID>.json` | `crew` (string, 26 chars), `name` (string), `kind` (`cf`, `od`, `db`, `gd`), `address` (string), `created_by_me` (bool), `joined_at` (time) |
| `claims.json` | this device's current claim (mirror of §6.4) |

Secrets go to the system's credential store through the `keyring` crate, service `dirttown-sync`, account `<crew ID>:<kind of secret>`: `device-key` (crew Worker), `drive-token` (drives), `cloudflare-token` (creator of a Cloudflare crew). Nothing secret is written to the app data folder.

App language: German when the system's display language is German (Windows UI language, or `LANG`/`LC_MESSAGES` starting with `de` on Linux); otherwise English. No setting in v1.

## 4. Game integration

All exact values below come from `docs/design.md` → "What the app relies on in the game" and the in-game tests (`results/ingame-tests.report.md`). Wording of log lines can change between builds: every log pattern is a hint; the saves folder watcher is the source of truth.

### 4.1 Folders

- Windows: `%APPDATA%\Dirt Town\<account id>\` with `saves\`, `backup\`, `backup\kept\`.
- Linux and Deck: `<Steam library>/steamapps/compatdata/5275590/pfx/drive_c/users/steamuser/AppData/Roaming/Dirt Town/<account id>/`. Libraries from `libraryfolders.vdf` in `~/.local/share/Steam/steamapps/`, `~/.steam/steam/steamapps/`, `~/.var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/`; every listed path is searched (SD card and second drives included).
- **Account:** each folder whose name is all digits is an account (the 32-bit Steam account ID). The app uses the account whose `saves\` changed most recently. Steam name: `PersonaName` of the entry with SteamID64 = 76561197960265728 + account ID in Steam's `config/loginusers.vdf`; fall back to `…` + the last four digits.
- **Game install:** the library folder that holds `steamapps/appmanifest_5275590.acf`.

### 4.2 Save header

Little-endian (to be confirmed, §13). Offsets:

| Bytes | Field |
|---|---|
| 0–7 | ASCII `DIGSAVEG` |
| 8–11 | format version, u32 (39 in game 0.2.0) |
| 12–19 | ground stamp, 8 bytes, shown as 16 hex characters |
| 20–23 | length L of the site recipe path, u32 |
| 24 … 24+L−1 | site recipe path, UTF-8 |
| next 4 | tick, u32 |
| rest | material table and compressed body; not read |

A file that does not start with `DIGSAVEG`, or whose L is above 4096, is not a save and is ignored.

### 4.3 Slots

- Pattern: `^(?<site>[a-z0-9_]+)(\.(?<n>[2-9]|[1-9][0-9]+))?\.save$` in `saves\`. Site display name: the stem with `_` as space, each word capitalised (`flower_hill` → "Flower Hill").
- **Lowest free slot** for a site: `<site>.save` if absent, else the smallest n ≥ 2 with `<site>.<n>.save` absent.
- The app writes only into slots it created (`slot_created_by_app`) and new slots, and only when (a) `dirttown.exe` is not running, or (b) the log's last state line is `main menu` and the slot is not the one named by the last `save: loaded`. Writes are temp file in `saves\` + rename.
- It never deletes or overwrites a slot it did not create. When a newer crew version arrives for a world whose slot the game created, the app places it into a new slot, adds the old file name to `superseded_slots` and points the world at the new slot.

### 4.4 Backups

`backup\<slot stem>-<date>-<time>.save`, pattern `^(?<slot>.+?)-(?<date>\d{8})-(?<time>\d{6})\.save$` (date and time format to be confirmed, §13). `backup\kept\` is ignored. Each backup is one earlier version of the world whose current or superseded slot has that stem; its date, play time (from its tick) and size come from the file.

### 4.5 Log

Files: `dirttown.log` (current run), `dirttown.prev.log`, `log\run.<date>-<time>.<pid>.log`, in the account folder's parent (`%APPDATA%\Dirt Town\`; to be confirmed, §13). The app tails `dirttown.log` from its end and rereads it from the start when it shrinks (new run).

| Pattern (regex, whole line after an optional timestamp prefix) | Meaning |
|---|---|
| `^Dirt Town (?<version>\d+\.\d+\.\d+) \((?<build>[0-9a-f]+)\)$` | first line: game version and build |
| `^save: loaded at tick (?<tick>\d+) .* from (?<path>.+)$` | a slot was opened |
| `^save: wrote (?<path>.+) at tick (?<tick>\d+)$` | a slot was written (autosave every 5 min and on leaving) |
| `^net: hosting on Steam` | this PC hosts |
| `^net: left the session` | the world was left |
| `^main menu` | back in the main menu |
| `^quit:` | the game is closing |
| `^data stamp: (?<stamp>[0-9a-f]{16})$` | the data stamp (logged when hosting) |
| `^steam: lobby (?<lobby>\d+) created$` | lobby of a hosted session (who played together, §13) |
| `^net: player (?<n>\d+) joined` | a player joined (count only) |

**Game running:** a process named `dirttown.exe` (Windows; on Linux the Proton process shows the same name), checked every 5 s.

### 4.6 Game build, language, mods

- **Game version and build:** first log line (above), kept from the last run.
- **Steam build:** `appmanifest_5275590.acf` keys `buildid`, `TargetBuildID` (an update waits when the two differ), `BetaKey` under `UserConfig` (absent = public branch). Readable with the game closed.
- **Game language:** key `language` (string) in the game's `settings.machine.toml` (location to be confirmed, §13). `de` → German game words; any other value or no file → English game words.
- **Mods:** each folder in the game's `mods\` (location to be confirmed, §13) and each Workshop item in `<library>/steamapps/workshop/content/5275590/<item id>/`. Mod id: `id` in the folder's `mod.toml`. **Fingerprint:** sha256 over the lines `<relative path>\t<size>\t<sha256 of file>\n` of all its files, sorted by path, paths with `/`. Workshop item and its update time from `steamapps/workshop/appworkshop_5275590.acf` (`timeupdated`).

### 4.7 The game's own words and row format

Shown in "Find it in the game" (§10.5) and in every world row's hint. Words depend on the game language, not the app language.

| | German game | English game (assumed, §13) |
|---|---|---|
| Load | Laden | Load |
| Continue / New / Host game | Fortsetzen / Neu / Spiel hosten | Continue / New / Host game |
| List heading | `BAUSTELLE: <SITE IN CAPITALS>` | `SITE: <SITE>` |
| Columns | `GESPEICHERT · GRÖSSE · SPIELZEIT` | `SAVED · SIZE · PLAY TIME` |
| Saved, under 1 min | `GERADE EBEN` | `JUST NOW` |
| Saved, 1–59 min | `VOR <m> MIN` | `<m> MIN AGO` |
| Saved, 1–23 h | `VOR <h> H` (rounded) | `<h> H AGO` |
| Saved, 1 day or more | `VOR <d> TAGEN` (assumed, §13) | `<d> DAYS AGO` |
| Size | `< 1 MB` below 1 MB, else whole MB rounded to nearest (`5 MB`) | same |
| Play time | §2 | §2 |

"Saved" uses the slot file's modification time on this PC.

## 5. Crew storage

### 5.1 Store contract

```rust
pub trait Store: Send + Sync {
    async fn list(&self, prefix: &str) -> Result<Vec<Entry>, StoreError>;      // Entry { path, size, written_at }
    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError>;
    async fn write_new(&self, path: &str, data: &[u8]) -> Result<(), StoreError>;  // AlreadyExists if present
    async fn write_own(&self, path: &str, data: &[u8]) -> Result<(), StoreError>;  // replaces; only own paths
    async fn delete(&self, path: &str) -> Result<(), StoreError>;              // NotFound is not an error
}
pub enum StoreError { AlreadyExists, NotFound, Unauthorized, Removed, LinkRenewed, TooLarge, Rejected, Quota, Network, Other(String) }
```

Paths are relative to the crew folder, `/`-separated, ASCII. **Own paths** of a device: `members/<device>.json`, `batons/<device>.json`. Every other path is written with `write_new` only. Contract tests (run against every adapter): write_new twice → AlreadyExists; write_own replaces; list by prefix returns exactly the paths under it; read of a missing path → NotFound; delete twice succeeds; 20 MB file round-trips; 60 MB file round-trips (in parts, Worker version 3; amendments); concurrent uploads in parts of the same path → exactly one succeeds; concurrent write_new of the same path from two clients → exactly one succeeds (Worker) or both bytes identical (content-addressed paths on drives).

### 5.2 Layout and file formats

Layout as in `docs/design.md` → Crew storage → Layout, plus `worlds/<world>/name/` (§13). All JSON files UTF-8, at most 64 KB.

**`crew.json`** (write once, creator): `layout` (int, 1), `name` (string, 1–40 chars), `created_at` (time), `created_by` (device ID).

**`members/<device>.json`** (own): `device` (device ID), `name` (string, Steam name), `app_version` (string), `platform` (`windows`, `linux`, `steamdeck`), `last_seen` (time; rewritten at start and every 5 min while the app runs), `game` (object: `version` string, `build` string, `steam_build` int or null, `steam_target_build` int or null, `branch` string or null, `data_stamp` string or null, `language` string or null), `mods` (array of objects: `id` string, `fingerprint` string, `workshop_item` int or null, `workshop_updated` int or null), `lobby` (string or null, last hosted or joined lobby, §13).

**`worlds/<world>/world.json`** (write once, first sharer): `world` (world ID), `site` (string), `recipe` (string), `ground_stamp` (string), `name` (string), `created_by` (device ID), `created_at` (time).

**`worlds/<world>/name/<time>-<device>.json`** (write once per rename): `name` (string, 1–60 chars), `device`, `at` (time). The newest by `at` (ties: device ID order) is the world's name.

**`worlds/<world>/v/<tick>-<device>-<h8>.json`** (write once); `<tick>` zero-padded to 10 digits: `world`, `parent` (path of the version it continues, or null for the first), `sha256`, `size` (int, bytes), `tick` (int), `format` (int), `game` (object as in members), `mods` (array as in members), `device`, `player` (string, Steam name), `with` (array of strings or null; §13), `uploaded_at` (time).

**`worlds/<world>/blobs/<sha256>.save`** (write once): the save file's bytes.

**`worlds/<world>/choice/<time>-<device>.json`** (write once): `chosen` (head path), `others` (array of head paths), `device`, `at` (time).

**`batons/<device>.json`** (own; the claim): `device`, `world` (world ID or null), `since` (time), `renewed_at` (time), `taken_over_from` (device ID or null).

### 5.3 Crew Worker (Cloudflare)

One Worker script per crew, name `dirttown-crew-<6 lower-case letters and digits>`, one Durable Object class `Crew` with SQLite storage, one object (`idFromName("crew")`). Base URL: `https://<script>.<account subdomain>.workers.dev`.

SQLite tables: `files(path TEXT, piece INT, data BLOB, PRIMARY KEY(path, piece))`; `meta(path TEXT PRIMARY KEY, size INT, written_at TEXT, writer TEXT)`; `devices(device TEXT PRIMARY KEY, name TEXT, key_hash TEXT, manager INT, joined_at TEXT)`; `config(key TEXT PRIMARY KEY, value TEXT)` with `join_code_hash`. Pieces are at most 2 MB; a file has at most 10 pieces (20 MB).

Secrets: `SETUP_SECRET` (Worker secret, set at setup, used once). Join code: 16 random bytes, Crockford base32. Device key: 32 random bytes, base64url. Only sha256 hashes of codes and keys are stored; comparisons are constant-time.

HTTP API (JSON unless stated; every request except `/v1/setup` and `/v1/join` carries `Authorization: Bearer <device key>`):

| Method and path | Who | Request | Response |
|---|---|---|---|
| `POST /v1/setup` | creator, once | header `X-Setup-Secret`; body `{ device, name, crew_name }` | `201 { key, join_code }`; the caller becomes a manager; later calls `410` |
| `POST /v1/join` | anyone with the join code | `{ join_code, device, name }` | `200 { key, crew_name, manager: false }`; `403` wrong code; a device that joins again gets a new key, its old key stops |
| `GET /v1/list?prefix=<p>&after=<path>` | member | | `200 { files: [{ path, size, written_at, writer }], next: <path or null> }` at most 1000 per page |
| `GET /v1/file?path=<p>` | member | | `200` bytes (`application/octet-stream`); `404` |
| `PUT /v1/file?path=<p>&mode=new\|own` | member | bytes | `201`; `409` exists (`new`); `403` own path of another device, or `own` on a non-own path; `413` above 20 MB; `422` `.save` not starting with `DIGSAVEG`, or a path outside the layout |
| `DELETE /v1/file?path=<p>` | member | | `204`; own paths only by their device; other paths only `worlds/*/v/*` and `worlds/*/blobs/*` (pruning) |
| `GET /v1/members` | member | | `200 { members: [{ device, name, manager, joined_at }] }` |
| `GET /v1/invite` | member | | `200 { join_code }` (§13) |
| `POST /v1/invite` | manager | | `200 { join_code }`; the old code stops at once; keys keep working |
| `POST /v1/members/<device>/manager` | manager | | `204` |
| `DELETE /v1/members/<device>` | manager, or the device itself (leave) | | `204`; deletes its key; `409` when it is the last manager |
| any | removed or unknown key | | `401 { error: "unknown_key" }` → the app shows the "removed" state (§10.4) |

Setup from the creator's app (Cloudflare API, token from §10.6):
1. `GET /client/v4/accounts` → account ID (the first; more than one → the creator picks).
2. `GET /client/v4/accounts/{id}/workers/subdomain` → subdomain; if none, `PUT` one named after the Steam name, made URL-safe.
3. `PUT /client/v4/accounts/{id}/workers/scripts/{script}` (multipart: module `worker.js`, metadata `{ main_module, compatibility_date, bindings: [{ type: "durable_object_namespace", name: "CREW", class_name: "Crew" }], migrations: { new_tag: "v1", new_sqlite_classes: ["Crew"] } }`).
4. `POST /client/v4/accounts/{id}/workers/scripts/{script}/subdomain` `{ enabled: true }`.
5. `PUT /client/v4/accounts/{id}/workers/scripts/{script}/secrets` `{ name: "SETUP_SECRET", text, type: "secret_text" }`.
6. `POST <base>/v1/setup` → device key and first join code; write `crew.json`.
Token permissions: Account · Workers Scripts · Edit, Account · Account Settings · Read (pre-filled link, §13). The token stays in the credential store for later Worker updates (the app updates the script when its embedded Worker version is newer).

### 5.4 Drive adapters

Each uses the provider's app-folder access (`docs/design.md` → Drives). The crew folder is `<app folder>/<crew ID>/`.

| | OneDrive (Microsoft Graph) | Dropbox | Google Drive |
|---|---|---|---|
| Scope | `Files.ReadWrite.AppFolder offline_access` | App folder | `https://www.googleapis.com/auth/drive.file` |
| Root | `/me/drive/special/approot:/<crew>/` | `/<crew>/` in the app folder | folder `Dirt Town Sync/<crew>` made by the app |
| list | children of each folder level, recursive under the prefix | `files/list_folder` recursive | `files.list` with `'<folder>' in parents`, recursive |
| read | `GET …:/<path>:/content` | `files/download` | `files.get?alt=media` |
| write_new | `PUT …:/<path>:/content?@microsoft.graph.conflictBehavior=fail`; above 4 MB an upload session with the same behaviour | `files/upload` mode `add`, `autorename: false` (conflict → AlreadyExists); above 150 MB not needed | look up the name in its folder → AlreadyExists, else `files.create` (multipart; resumable above 5 MB) |
| write_own | same with `replace` | mode `overwrite` | `files.update` of the file found by name |
| delete | `DELETE` | `files/delete_v2` | `files.delete` |

The creator signs in with the system browser (OAuth with PKCE, loopback redirect `http://127.0.0.1:<port>/`). The invite carries the creator's refresh token for that folder (§7). Renewing the link revokes that token and makes a new one; every member's next request fails with LinkRenewed and the app shows the "open the new link" state (§10.4). Drives have no member list of their own: members are the `members/*.json` files; "Remove" does not exist for drives.

## 6. Sync rules

### 6.1 Timing

| What | When |
|---|---|
| Catch up (list, download, place) | at start, every 5 min, when the network returns, and 10 s after any `save: wrote` of another device seen in a list |
| Upload a version | after each `save: wrote` of a crew world's slot, once the file size has not changed for 2 s |
| Member file | at start, every 5 min, and when game build, language or mods change |
| Claim renewal | every 60 s while this PC has a crew world open |
| Readiness and differences | after each catch up |

### 6.2 Versions and the newest version

A world's **heads** are its versions that no other version names as `parent`. Its **chosen choice** is its newest `choice/` file whose `chosen` and `others` together contain every current head. The **main head** is the chosen head when such a choice exists, else the head with the highest tick (ties: newest `uploaded_at`, then device ID). More than one head and no covering choice → the world is in the **two versions** state (§10.8). Every head that is not the main head is a **copy**: it gets its own row "<name> (<player>'s copy)" and its own local slot, and can be played; its new versions continue that head.

Upload: compute sha256; `write_new` the blob (AlreadyExists is fine); `write_new` the version file with `parent` = the version this slot was last placed from or uploaded as. A slot whose content is not in any version and whose world's main head changed meanwhile uploads with its old parent, which makes a second head (fork).

### 6.3 Placing on this PC

For each crew world, when its main head (and each copy head) is not the content of its slot: download the blob, check it (header valid; `format` ≤ the highest format of any local save; the version's `steam_build` ≤ this PC's `buildid`, or equal game versions when either build is unknown; a slot of the same site exists or has existed on this PC), then write it when safe (§4.3) into the world's app-created slot, or a new lowest free slot. Failed check: world state "Newer save waits for a game update" (build) or not placed with the row "Can't be placed on this PC yet" (other checks; §10.12). A slot whose content is newer than any version (played here, not yet uploaded) is never replaced: upload first.

The same content arriving through Steam Cloud and the crew is one world: slots are matched to worlds by sha256 of their content.

### 6.4 Claims and take over

- When this PC's log shows `save: loaded` for a crew world's slot: write the claim (`world`, `since` = now, `renewed_at` = now); renew every 60 s; on `net: left the session`, `main menu`, `quit:` or the game process ending: upload the last version (if any), then write the claim with `world: null`.
- A claim is **valid** while `renewed_at` is less than 10 min old (by the reader's clock, allowing 2 min skew: compare with the newest `written_at` the store reports, §13). Among valid claims on one world the earliest `since` wins, except that a claim with `taken_over_from` beats the claim it took over.
- Another device's valid claim on a world → state "<name> is playing" (§10.2). A claim whose `renewed_at` is more than 2 min old → "<name>'s PC stopped responding <m> min ago", where m = whole minutes since `renewed_at`; "free again in <10 − m> min".
- **Take over** (after its confirmation): write own claim with `since` = now and `taken_over_from` = the stale device. If the stale device returns and uploads, its version becomes a second head (fork).
- Loading a world that another device validly claims → the warning notification (§9.2) within 60 s.

### 6.5 Pruning

Any member, after a catch up, may delete versions beyond the newest 5 per world by `uploaded_at`, never a head, never the chosen head of the newest choice; then blobs that no remaining version names. Deletes are best effort.

### 6.6 Restore

"Play this version again" copies the chosen backup or crew version into the lowest free slot of its site (§4.3), as a new private world named "<name> (<d Mon>)" (date of that version in the app language: "10 Dec", "10. Dez."). Nothing in `saves\` or `backup\` is changed otherwise.

### 6.7 New games

A new slot that the app did not create and whose content matches no known world starts a new local world: private unless "Share new games with the crew automatically" is on; name suggested (§6.8). When another world of the same site exists, the app shows the "new game" bar and notification naming the most recently played other world of that site.

### 6.8 Names

Suggested name: "<Site> · with <names>" when the players are known (§13), else "<Site> · <d Mon>" of the first save; on first start (no crew yet) "<Site> · started <d Mon>". A suggested name is shown with "Suggested name · choose Rename to change it" until renamed. Renaming a shared world writes `worlds/<world>/name/…`.

### 6.9 Crew readiness and differences

Members counted: `last_seen` within 14 days. Reference per value: the most common value among counted members; tie → this PC's value. Lines, in this order, one per member and difference: game update waiting (`steam_target_build` ≠ `steam_build`) → "<n>: game update waiting in Steam" with "Open in Steam" (`steam://nav/games/details/5275590`); game differs (data stamp when every counted member has one, else Steam build) → "<n>: different game version (<version>)" (§10.12); mod missing → "<n>: no <mod>" with "Open Workshop page" (`steam://url/CommunityFilePage/<item>`, or the web page when no Workshop item); mod fingerprint differs → "<n>: different version of <mod>" with the same link. No lines → "Ready to play together".

### 6.10 Warnings for this PC

On a crew world's details, shown whenever they apply: this PC lacks a mod of the main head's `mods`; has a different fingerprint; or has an older Steam build than the main head's (then the world is not placed, §6.3). A notification "Before you play <world>" is sent when `save: loaded` names such a world (§9.2).

## 7. Invite

Link: `https://<project site>/join#<kind>.<address>.<secret>` (`docs/design.md` → Invite). Deep link: `dirttown-sync://join#<same>`.

| kind | address | secret |
|---|---|---|
| `cf` | base64url of the Worker host | join code |
| `od`, `db`, `gd` | base64url of the provider's folder ID | base64url of `{ "refresh_token": …, "client": … }` |

The join page (static, GitHub Pages) reads the part after `#` in the browser only, tries `dirttown-sync://join#…`, and offers the download after 1.5 s. The app accepts the link from the deep link, from the paste fields (first start, Settings), and from the clipboard when the window opens with a link in it (offered, not used silently). An unreadable link → error text (§10.12). Opening a link for a crew already joined → opens that crew.

Copy invite: crew Worker → `GET /v1/invite` gives the current code; drives → the link stored at creation (only the creator has it).

## 8. Who manages the crew

Crew Worker only. The creator is the first manager. Managers can: remove a member (`DELETE /v1/members/<device>`), make a new invite link (`POST /v1/invite`), make another member a manager (`POST /v1/members/<device>/manager`). A crew keeps at least one manager. Drives: only the creator can make a new link; nobody can remove a single member. Non-managers see "Managed by <names>" (§10.4).

## 9. App shell

### 9.1 Window, tray, start

- Single instance: a second start passes its arguments (deep link) to the first and exits.
- Windows: the app starts with Windows when "Start with Windows" is on (Tauri autostart), into the tray without a window. Tray icon left-click opens the window; right-click opens the menu (§10.11). Closing the window keeps the app in the tray. "Quit" ends it.
- Window: min size 480×600, remembers size and position. Light and dark follow the system; their values are tokens (§14).
- Layout: effective width = window width ÷ (text scale). ≥ 1000 px: navigation pane + worlds list with details beside it; 700–999 px: navigation pane + one column (details open as a page with Back); < 700 px: navigation as top tabs + one column. Text sizes follow Windows text scaling; base 14 px (Deck 17 px).

### 9.2 Notifications (Windows, Linux desktop)

| When | Title / body / button (text keys) |
|---|---|
| this PC loads a world another device validly claims | `worlds.n_playing_w` / `toast.just_opened_too_go…` / `worlds.show_world` |
| this PC loads a crew world with a mod or build warning | `toast.before_play_w` / `extra.mod_missing_toast` / `worlds.show_world` |
| a new game was started next to an earlier world of the site | `toast.new_flower_hill_game` (parameterised, §10.12) / `news.earlier_world_w_still…` / `news.show` |
| short confirmations (copied, link opened) | §12, "Notifications and short messages" |

Deck Game Mode: no notifications; the same texts show as bars in the window (§11).

### 9.3 Texts

One table per language (`app/ui/i18n/en.json`, `de.json`) with the keys of §12; placeholders `{name}` style; the prototype's keys and texts are binding. Names, world names and numbers are parameters, never part of a key. Game words come from §4.7, not from these tables.

### 9.4 Packaging and update

Windows: NSIS installer (unsigned), per-user install. Linux/Deck: AppImage. Releases on GitHub; Tauri updater with its own signing key checks at start and every 24 h; "Check for updates" in Settings checks now.

## 10. Screens

### 10.1 How to open the reference

`results/mockup/proto2.1.html?show=<state>&frame=<f>&theme=<t>&text=<s>&lang=<l>&game=<g>&together=<w>`; `frame` = `win1366` (default), `win1920`, `narrow`, `deck`; `theme` = `light`, `dark`; `text` = `100`, `150`; `lang` = `en`, `de`; `game` = `de`, `en` (the game's language); `together` = `known`, `host` (whether players of a session are known); `opt-playing`, `opt-name`, `opt-fork` keep their default (the approved proposal). `?demo` hides the design pane.

**What the prototype fakes** (the app must do these for real): all data; time stands still at Sun 13 Dec 2026, 11:20; progress and "playing" states are fixed; browser pages and sign-ins are not opened; Copy, Open in Steam, Open Workshop page, Leave crew, Check for updates and Quit only show a message; Windows notifications are drawn inside the window; the tray sits on a drawn desktop; on the Deck, keyboard keys stand for controller buttons; join is shown on a friend's PC (Finn) and the member view on Dana's PC; icons are placeholders for Fluent UI System Icons.

Common rules: every action button is a real button reachable by Tab (Windows) or the D-pad (Deck), with a visible focus ring; nothing depends on hover; dialogs focus their main button, Esc cancels; each state uses its own state token pair (§14: `state.ok`, `state.sync`, `state.wait`, `state.play`, `state.local`, `state.fork`, `state.you`); every chip carries an icon and words, so no state depends on colour alone. Everything about colours, surfaces, type, borders, icons and motion is in §14 and nowhere else.

### 10.2 Worlds

States: `home` (Anna playing one world, one receiving), `two-playing` (two worlds played by different members), `you-playing` (this PC playing: sending; another world waiting for the game to close), `stale` (a member's PC stopped responding), `stale-confirm`, `stale-done`, `newgame`, `fork-list`, `join-progress`, `join-done`; at `frame=narrow` and `frame=deck`; with `together=host`.

- Header: "Worlds", subtitle (`worlds.pc_shared_c`, or `worlds.shared_by_c` on a member's PC with no worlds of their own), crew status pill (`worlds.ready_play_together` or `worlds.3_differences_game_or` with the count as parameter) → opens Crew.
- Bars above the list, in this order: news bar (§10.3), then the playing banner: one world played → `worlds.n_playing_w` · `worlds.since_m` + `worlds.join_game_or_wait` + "Show world"; several → `worlds.c_worlds_being_played` with one line and "Show world" per world + `worlds.join_one_these_games`; a stopped-responding claim → the attention bar (`state.wait` tokens; `worlds.n_pc_stopped_responding` …) with "Take over…" (and "Show world" when details are not beside the list).
- List grouped by site (site name, `worlds.1_world` / `worlds.c_worlds`), sites in order of their newest save; inside a site, newest first. Row: name (or `common.name_world` in italics when unnamed), state chip (§12 World states; `{n} is playing` / `{n}'s PC stopped responding` for claims), Shared/Private, meta line (`worlds.last_played_t` · who · play time; while played `worlds.playing_now_who` · `worlds.last_save_arrived_t`; stale `worlds.n_last_save_arrived`), hint line `common.game` + `<Site> → <Load word> → <row>` (§4.7).
- Selecting a row: wide layout selects it and shows details beside the list; otherwise opens details as a page with Back. A row in the two-versions state opens Two versions.
- "who" text: "<host>, with <names>" when players are known, else the host only (`together=host`); "You" for this PC.
- Empty: no worlds on this PC and none shared → `first.no_dirt_town_saves` card (§10.4 first start).
- Errors: crew storage unreachable → a grey bar `extra.offline_title` / `extra.offline_body` above the list; rows keep their last state with the chip `extra.state_waiting_connection` for worlds with pending uploads.

### 10.3 Bars in the window (news)

From the `news.*` keys: new game (`newgame`), joined and getting worlds (`join-progress`), all worlds arrived (`join-done`), the crew's choice made (`fork-done`), switched to the copy, two versions waiting (`fork-list`), Game Mode has no tray (`tray` at `frame=deck`), shared, taken over (`stale-done`), member removed (`crew-removed`), new link made (`crew-renewed`), new manager. Each bar has a close button (`common.close`) except progress. A bar stays until closed or until its cause ends (progress until all worlds arrived).

### 10.4 First start, joining, crew

**First start** (`first`): game found card (`first.dirt_town_v_found`, `first.steam_account` · `first.c_worlds_2_sites` or `first.no_saves_yet`); crew explanation; "Create a crew" (→ §10.6); "Join a friend's crew" with paste field and "Join" (→ join dialog). Below: this PC's worlds by site with suggested names (§6.8), each opening details without crew actions.
- Game not found: card `extra.game_not_found_title` / `extra.game_not_found_body` with "Choose folder…" (`extra.choose_folder`); the chosen folder is checked for an account folder with `saves\`; failure → `extra.folder_no_saves`.
- Several accounts: the most recently used one (§4.1); no picker in v1.

**Join** (`join-ask`, `join-progress`, `join-done`; shown on a new member's PC): dialog `dialog.join_n_crew` with the members' initials, crew name, `crew.c_members` · worlds count, the two explanation lines; "Join crew" / "Cancel". Joining: `POST /v1/join` (Worker) or reading the drive folder; then every shared world is downloaded and placed (§6.3) with "Receiving · p %" / "Waiting to receive" chips and the joining bar; then the "all arrived" bar.
- Errors: unreadable link → `extra.invite_unreadable`; code no longer valid (`403`) → `extra.invite_expired`; already in this crew → opens Crew; network → `extra.join_offline`.

**Crew** (`crew`, `crew-ready`, `crew-managers`, `crew-make-manager`, `crew-member`, `crew-remove`, `crew-removed`, `crew-renew`, `crew-renewed`, `crew-drive`, `crew-renew-drive`; at `narrow` and `deck`):
- Header: crew name; `crew.c_members` · `crew.3_shared_worlds` (count) · `crew.stored` with `common.n_cloudflare_account` or `common.n_onedrive` (and Dropbox/Google forms, §10.12).
- Readiness card: "Ready to play together" with the shared version and mods, or "Not ready to play together yet" with one line per difference (§6.9) and its link button.
- Members: caption by role: manager (`crew.managers_can_remove_members`), drive creator (`crew.onedrive_single_member_can`, provider name as parameter), non-manager (`crew.managed_by_names_ask`). Rows: initial avatar (colour token `avatar.<n>` by member order) with presence dot (`presence.online` = `last_seen` < 10 min, `presence.playing` = valid claim on a crew world, `presence.offline` otherwise), name ("You (<name>)" for this PC; "<name> · created the crew" for the creator), "Manager" badge, presence text and device (`Windows PC`, `Linux PC`, `Steam Deck`, `This PC`), game version (+ update waiting) and mods. For a manager viewing: "Make manager…" on non-managers and "Remove…" on everyone except themselves. Caption under the list explains the dots (`crew.green_online_purple_playing`; its colour words follow §14).
- Invite card: masked link (`…/join#<kind>.<address>.••••••••`), "Copy invite" (copies the full link, then message `toast.invite_link_copied_paste`), explanation; for managers (drives: the creator) "Make a new link…" with its one-line consequence.
- Storage row: provider, used space (Worker: sum of `meta.size`; drives: the provider's quota call), plan or folder, "each world keeps its last 5 versions here", set up by whom.
- Dialogs: remove (`dialog.remove_n_from_crew` …), make manager (`dialog.make_n_manager` …), new link (Worker / drive texts).
- After removal or renewal: the bars of §10.3. A removed device's next request gets `401` → that PC shows `extra.removed_title` / `extra.removed_body` on Crew and stops syncing that crew (worlds stay in the game). A drive member after renewal → `extra.link_renewed_title` / `extra.link_renewed_body` with the paste field.

### 10.5 World details

States: `detail`, `detail-rename`, `detail-private`, `detail-restore`, `detail-restored`, `warn-playing`, `warn-mod`, `warn-modver`, `warn-oldgame`, `fork-copy`, `fork-copy-confirm`; with `game=en`, `lang=de`, `together=host`.

- Order: Back (page layout only); warnings (playing / just opened too / stopped responding when not already said by the list's banner; mod, mod version, older game: `detail.pc_doesn_t_have`, `detail.m_different_version`, `detail.ben_saved_world_game` with their link buttons); name + "Rename"; suggested-name note; chip + Shared/Private; restored bar; copy card for a kept copy ("The crew chose the other version" + "Continue with this version instead…"); **Find it in the game** card (§4.7: site → Load word → "this row", then the game's heading, column labels and the row); sharing card (shared: crew name, `detail.after_each_save_friends` + since; "Stop sharing" — not shown on a member's own view of a copy; private: "Only on this PC" + "Share with crew"; no crew: `detail.create_or_join_crew`); Last played facts (When, By, Play time, Game version, Mods with per-mod warnings); Earlier versions (explanation, rows newest first: date, where badges "On this PC"/"In the crew", who · play time, "Current" or "Play this version again").
- Rename: inline field with the current name (placeholder `detail.name_world_e_g`), Save / Cancel; empty → keeps the old name; 1–60 characters.
- Share with crew: creates `world.json`, uploads the first version; chip "Sending · p %"; bar `news.shared_c`. Stop sharing: dialog; the world becomes private here; friends keep their copies; no new versions from this PC.
- Play this version again: dialog; then §6.6; the new world opens with the restored bar.
- Errors: backup file missing → `extra.version_missing`; no free disk space → `extra.disk_full`; game running in this slot → Rename and Share still work; restore waits until safe and says `extra.restore_waits`.

### 10.6 Create a crew

States: `create`, `create-cf-account`, `create-cf-token`, `create-cf-paste`, `create-cf-setup`, `create-name`, `create-done`, `create-drive`, `create-done-drive`.

- Stepper Where → Set up → Name → Invite; Cancel returns to where the flow started.
- Where: four choices (Cloudflare recommended; drives with `create.removing_member_means_everyone`), each with "You need: …"; Next.
- Cloudflare: account step ("Open Cloudflare sign-up" opens `https://dash.cloudflare.com/sign-up` in the browser); token step ("Open the token page" opens the token page with permissions pre-filled, §13); paste step (password field; "Set up storage" → §5.3 steps, shown as the checklist with progress); errors: token rejected → `extra.token_rejected`; missing permission → `extra.token_permission`; Cloudflare unreachable or a step failing → `extra.setup_failed` with "Try again" (`extra.try_again`), steps already done are not repeated.
- Drive: "Sign in with <provider>" opens the browser (§5.4); success → "Signed in" bar with the folder path; failure or cancel → `extra.signin_failed`.
- Name: crew name 1–40 characters, default empty in the app (the prototype shows the example name); "Create crew" writes `crew.json`.
- Invite: success bar, masked link, "Copy invite", how to share; drives: the attention note (`state.wait` tokens) `create.keep_link_within_crew`; "Share your worlds" list with Private/Shared switches (default Private); Done → Crew.

### 10.7 Who is playing, stopped responding, take over

States: `home`, `two-playing`, `stale`, `stale-confirm`, `stale-done`; rules in §6.4. Take over dialog `dialog.take_over_w` with its two paragraphs; "Take over" / "Cancel". After: chip "Yours to play now", bar `news.w_yours_play_now`.

### 10.8 Two versions

States: `fork-list`, `fork`, `fork-done`, `fork-copy`, `fork-copy-confirm`; `opt-fork=cards` (approved).
- Page: title `fork.two_versions_w`, explanation, rules line (`fork.anyone_crew_can_choose`), common start (`fork.both_started_from_d`), one card per head (player, with whom or `fork.hosted_by_n`, saved, play time with the added time, game, mods, what the other is kept as, "Continue with <n>'s"). More than two heads → one card each, in a wrapping grid.
- Choosing writes `choice/…` (§5.2); bar `news.crew_continues_n_version`; the other head becomes a copy row. A choice that arrives from another member first wins; this PC then shows the bar for that choice and no error.
- Copy details: card with "Continue with this version instead…" → dialog → writes a new choice with this head chosen.

### 10.9 After "Neu"

State `newgame`; rules in §6.7. The bar and the notification name the earlier world by its name without the site ("sand pit with Anna") and use the game's Load word.

### 10.10 Settings

State `settings` (and `frame=deck`). Sections: Game (found + saves path; Steam account and its last digits; game language as read, §4.6), Sharing (Windows: "Start with Windows"; Linux: "Start at login" (`extra.start_at_login`); Deck: "Keep sharing in the background"; "Share new games with the crew automatically"), Crews (one row per crew with Open and "Leave crew…"; "Join another crew" with paste field; "Create another crew"), About (version, update state, "Check for updates").
- Leave crew: dialog `extra.leave_title` / `extra.leave_body` / `extra.leave_button`; then `DELETE /v1/members/<self>` (Worker) or forgetting the drive access, deleting own member and claim files; worlds stay in the game as private worlds.

### 10.11 Tray menu (Windows)

State `tray`. Up to three status lines (who plays which world; receiving/sending with percent; differences count), then Open worlds, Crew status, Settings, separator, "Quit (stops sharing)". Linux desktop: the same menu through the tray plugin. Deck: §11.

### 10.12 Texts not in the prototype, and parameterised forms

Texts the build needs that the prototype has no state for:

| Key | EN | DE |
|---|---|---|
| `extra.offline_title` | Can't reach the crew's storage. | Der Speicher der Crew ist nicht erreichbar. |
| `extra.offline_body` | Your saves are sent as soon as the connection is back. | Deine Speicherstände werden gesendet, sobald die Verbindung wieder da ist. |
| `extra.state_waiting_connection` | Waiting for the connection | Wartet auf Verbindung |
| `extra.game_not_found_title` | Dirt Town wasn't found on this PC. | Dirt Town wurde auf diesem PC nicht gefunden. |
| `extra.game_not_found_body` | Start the game once, or choose its save folder. | Starte das Spiel einmal oder wähl seinen Speicherordner. |
| `extra.choose_folder` | Choose folder… | Ordner wählen … |
| `extra.folder_no_saves` | This folder has no Dirt Town saves. | In diesem Ordner sind keine Speicherstände von Dirt Town. |
| `extra.invite_unreadable` | This isn't a crew invite link. Copy the whole link and try again. | Das ist kein Einladungslink für eine Crew. Kopier den ganzen Link und versuch es noch einmal. |
| `extra.invite_expired` | This invite link no longer works. Ask for a new one. | Dieser Einladungslink funktioniert nicht mehr. Frag nach einem neuen. |
| `extra.join_offline` | Can't join right now: no connection to the crew's storage. Try again later. | Beitreten geht gerade nicht: keine Verbindung zum Speicher der Crew. Versuch es später noch einmal. |
| `extra.removed_title` | You're no longer in {crew}. | Du bist nicht mehr in {crew}. |
| `extra.removed_body` | Worlds from the crew stay in your game. To come back, ask for a new invite. | Die Welten der Crew bleiben in deinem Spiel. Um zurückzukommen, frag nach einer neuen Einladung. |
| `extra.link_renewed_title` | {crew} has a new invite link. | {crew} hat einen neuen Einladungslink. |
| `extra.link_renewed_body` | Open or paste the new link to keep sharing. | Öffne den neuen Link oder füg ihn ein, um weiter zu teilen. |
| `extra.version_missing` | This version is no longer on this PC. | Diese Version ist nicht mehr auf diesem PC. |
| `extra.disk_full` | There's not enough space on this PC to add the save. | Auf diesem PC ist nicht genug Platz für den Speicherstand. |
| `extra.restore_waits` | It's added as soon as you're back in the game's main menu. | Er kommt dazu, sobald du wieder im Hauptmenü des Spiels bist. |
| `extra.token_rejected` | Cloudflare didn't accept this token. Copy it again from the token page. | Cloudflare hat diesen Token nicht angenommen. Kopier ihn noch einmal von der Token-Seite. |
| `extra.token_permission` | This token can't set up storage. Create it again from the token page in this app. | Mit diesem Token lässt sich kein Speicher einrichten. Erstell ihn noch einmal über die Token-Seite in dieser App. |
| `extra.setup_failed` | Setting up didn't finish. Nothing is lost; try again. | Das Einrichten ist nicht fertig geworden. Es geht nichts verloren; versuch es noch einmal. |
| `extra.try_again` | Try again | Noch einmal versuchen |
| `extra.signin_failed` | Signing in didn't work. Try again. | Die Anmeldung hat nicht geklappt. Versuch es noch einmal. |
| `extra.cant_place` | Can't be placed on this PC yet | Kann auf diesem PC noch nicht abgelegt werden |
| `extra.different_game_version` | {n}: different game version ({v}) | {n}: andere Spielversion ({v}) |
| `extra.n_dropbox` | {n}'s Dropbox | {n}s Dropbox |
| `extra.n_google_drive` | {n}'s Google Drive | {n}s Google Drive |
| `extra.start_at_login` | Start at login | Bei der Anmeldung starten |
| `extra.leave_title` | Leave {crew}? | {crew} verlassen? |
| `extra.leave_body` | This PC stops sending and receiving the crew's worlds. The worlds stay in your game. | Dieser PC sendet und empfängt die Welten der Crew nicht mehr. Die Welten bleiben in deinem Spiel. |
| `extra.leave_button` | Leave crew | Crew verlassen |
| `extra.mod_missing_toast` | {mod} is missing on this PC. The world was last played with it. | Auf diesem PC fehlt {mod}. Die Welt wurde zuletzt damit gespielt. |

Prototype texts with names written in; the build uses these parameterised forms (same keys as §12):

| Key | EN | DE |
|---|---|---|
| `state.new_save_from_ben` | New save from {n} · arrives when the game closes | Neuer Speicherstand von {n} · kommt, sobald das Spiel geschlossen ist |
| `news.new_flower_hill_game`, `toast.new_flower_hill_game` | New {site} game started(.) | Neues Spiel auf {site} begonnen(.) |
| `news.find_them_dirt_town` | Find them in Dirt Town on {sites}, under {load}. | Du findest sie in Dirt Town bei {sites} unter {load}. |
| `news.ben_anna_each_played` | {names} each played their own copy. | {names} haben jeweils ihre eigene Kopie gespielt. |
| `news.continue_from_anna_last` | You continue from {n}'s last save. In the game: {site} → {load} → {row}. If {n}'s PC comes back with newer play, the crew picks one version. | Du machst bei {n}s letztem Speicherstand weiter. Im Spiel: {site} → {load} → {row}. Meldet sich {n}s PC mit neuerem Spielstand zurück, wählt die Crew eine Version. |
| `news.ben_pc_can_t` | {n}'s PC can't send or receive the crew's worlds any more. Worlds already on it stay there. | {n}s PC kann die Welten der Crew nicht mehr senden oder empfangen. Welten, die schon dort sind, bleiben dort. |
| `detail.anna_playing_world_just` | {n} is playing this world, and you just opened it too. | {n} spielt diese Welt, und du hast sie gerade auch geöffnet. |
| `detail.go_back_game_main` | … Or join {n}'s game instead. | … Oder tritt stattdessen {n}s Spiel bei. |
| `detail.river_crossing_was_last` | {w} was last played with it. If you open it with "{host}" without the mod, its {mod} machines are left out while you play (they come back when someone plays with the mod), and friends who have it can't join you. | {w} wurde zuletzt damit gespielt. Öffnest du sie ohne den Mod mit „{host}“, fehlen beim Spielen ihre {mod}-Maschinen (sie kommen zurück, sobald jemand mit dem Mod spielt), und Freunde mit dem Mod können dir nicht beitreten. |
| `detail.river_crossing_was_last_2` | {w} was last played with {n}'s {mod}, which differs from yours. If the game sees them as different, friends can't join you. Get the newest one from the Workshop, or ask {n} which version they have. | {w} wurde zuletzt mit {n}s {mod} gespielt, und das unterscheidet sich von deinem. Sieht das Spiel sie als verschieden an, können Freunde dir nicht beitreten. Hol dir die neueste Version aus dem Workshop oder frag {n}, welche Version da läuft. |
| `detail.ben_saved_world_game` | {n} saved this world with game version {v}. | {n} hat diese Welt mit Spielversion {v} gespeichert. |
| `crew.set_up_by_paul` | Set up by {n} | Eingerichtet von {n} |
| `crew.no_big_excavator` | no {mod} | kein {mod} |
| `crew.different_version_road_kit` | different version of {mod} | andere Version von {mod} |
| `create.sunday_diggers_ready` | {crew} is ready. | {crew} ist bereit. |
| `fork.ben_anna_each_played` | {names} each played their own copy of the version from {d}. Choose which one the crew continues. | {names} haben jeweils ihre eigene Kopie der Version vom {d} gespielt. Wähl, mit welcher die Crew weiterspielt. |
| `dialog.do_only_if_anna` | Do this only if {n} isn't playing any more. You continue from {n}'s last save; anything played after it stays on {n}'s PC. | Mach das nur, wenn {n} nicht mehr spielt. Du machst bei {n}s letztem Speicherstand weiter; was danach gespielt wurde, bleibt auf {n}s PC. |
| `toast.big_excavator_missing_pc` | see `extra.mod_missing_toast` | |

`{names}` joins with ", " and " and " / " und ". The German genitive adds "s" to the name (names ending in s, ß, x, z take an apostrophe: "Klaus'"). The prototype's placeholder messages `toast.real_app_asks_first` and `toast.real_app_app_quits` are not built: Leave crew uses its dialog (§10.10), Quit quits.

## 11. Linux and Steam Deck

Per `docs/design.md` → Linux and Steam Deck.

- **Daemon:** `dirttown-sync --daemon` runs `core` without UI. The window, when open, connects to `$XDG_RUNTIME_DIR/dirttown-sync.sock` (JSON lines: requests from the window, events from the daemon) instead of running sync itself. Only one of daemon or window does sync.
- **systemd user unit** written on first start (Linux and Deck, when "Keep sharing in the background" / "Start at login" is on) to `~/.config/systemd/user/dirttown-sync.service`, then `systemctl --user enable --now dirttown-sync.service`:
  ```
  [Unit]
  Description=Dirt Town Sync
  After=network-online.target
  [Service]
  ExecStart=<path of the AppImage, from $APPIMAGE> --daemon
  Restart=on-failure
  RestartSec=30
  [Install]
  WantedBy=default.target
  ```
  Turning the setting off: `disable --now` and remove the file. If the AppImage moves, the next window start rewrites `ExecStart`.
- **Game Mode:** the window is added to Steam as a non-Steam game by the user (the app offers "Add to Steam" in Settings on the Deck only when Steam's `shortcuts.vdf` can be written while Steam is closed; otherwise it shows the steps; §13). Full-screen, no title bar, the Deck layout (§9.1, base 17 px, targets ≥ 44 px), status bar with app name and time, button hints at the bottom (`deck.*` keys): A Select, B Back, Y Crew (Worlds) or Copy invite (Crew), X Rename (details). News and confirmations show as bars inside the window, never as notifications.
- **Controller:** Steam Input layout shipped with the app: D-pad and left stick → arrow keys; A → Enter; B → Escape; X → `x`; Y → `y`; L1/R1 → previous/next section (Worlds, Crew, Settings); Start → Settings. Focus moves spatially with the arrow keys; on opening a screen the focus is on its navigation item.
- **Paste invite:** every screen that joins has a paste field; the link from Steam chat cannot open the app in Game Mode.
- **Two devices, one account:** worlds matched by content hash (§6.3).

## 12. UI texts (from the prototype)

Keys are stable; the build's text tables use them. Placeholders: `{n}` member name, `{w}` world name, `{c}` count or crew name, `{d}` date, `{t}` relative time, `{p}` percent, `{v}` version, `{m}` mod or minutes, `{s}` site or storage, `{load}`/`{host}` game words (§4.7), `{row}` the game's row (§4.7), `{names}` joined names. Relative times and dates in the app language follow the prototype's format (EN "11 h ago", "Sat 12 Dec, 21:40"; DE "vor 11 Std.", "Sa, 12. Dez., 21:40"; sizes and decimals in the German style).

#### Window, navigation and shared parts

| Key | EN | DE |
|---|---|---|
| `common.worlds` | Worlds | Welten |
| `common.crew` | Crew | Crew |
| `common.settings` | Settings | Einstellungen |
| `common.sections` | Sections | Bereiche |
| `common.no_crew_yet` | No crew yet | Noch keine Crew |
| `common.n_playing` | {n} is playing | {n} spielt |
| `common.n_pc_stopped_responding` | {n}’s PC stopped responding | {n}s PC antwortet nicht mehr |
| `common.shared` | Shared | Geteilt |
| `common.private` | Private | Privat |
| `common.close` | Close | Schließen |
| `common.game` | In the game: | Im Spiel: |
| `common.n_onedrive` | {n}’s OneDrive | {n}s OneDrive |
| `common.n_cloudflare_account` | {n}’s Cloudflare account | {n}s Cloudflare-Konto |
| `common.started_d` | {s} · started {d} | {s} · begonnen am {d} |
| `common.w_n_copy` | {w} ({n}’s copy) | {w} ({n}s Kopie) |
| `common.name_world` | Name this world | Gib dieser Welt einen Namen |
| `common.b` | {a} and {b} | {a} und {b} |

#### World states (chips)

| Key | EN | DE |
|---|---|---|
| `state.only_pc` | Only on this PC | Nur auf diesem PC |
| `state.up_date` | Up to date | Aktuell |
| `state.re_playing_only_pc` | You’re playing · only on this PC | Du spielst · nur auf diesem PC |
| `state.sending_save_p` | Sending your save · {p} % | Sende deinen Speicherstand · {p} % |
| `state.yours_play_now` | Yours to play now | Jetzt bist du dran |
| `state.receiving_n_save_p` | Receiving {n}’s save · {p} % | Empfange {n}s Speicherstand · {p} % |
| `state.new_save_from_ben` | New save from Ben · arrives when the game closes | Neuer Speicherstand von Ben · kommt, sobald das Spiel geschlossen ist |
| `state.two_versions_choose_one` | Two versions · choose one | Zwei Versionen · wähl eine |
| `state.newer_save_waits_game` | Newer save waits for a game update | Neuerer Speicherstand wartet auf ein Spiel-Update |
| `state.receiving_p` | Receiving · {p} % | Wird empfangen · {p} % |
| `state.waiting_receive` | Waiting to receive | Wartet auf Empfang |
| `state.kept_as_copy` | Kept as a copy | Als Kopie behalten |
| `state.sending_p` | Sending · {p} % | Wird gesendet · {p} % |

#### Worlds (list)

| Key | EN | DE |
|---|---|---|
| `worlds.shared_by_c` | Shared by {c} | Geteilt von {c} |
| `worlds.pc_shared_c` | On this PC and shared with {c} | Auf diesem PC und mit {c} geteilt |
| `worlds.1_world` | 1 world | 1 Welt |
| `worlds.c_worlds` | {c} worlds | {c} Welten |
| `worlds.playing_now_who` | Playing now: {who} | Wird gerade gespielt: {who} |
| `worlds.last_save_arrived_t` | last save arrived {t} | letzter Speicherstand kam {t} |
| `worlds.n_last_save_arrived` | {n}’s last save arrived {t} | {n}s letzter Speicherstand kam {t} |
| `worlds.last_played_t` | Last played {t} | Zuletzt gespielt {t} |
| `worlds.ready_play_together` | Ready to play together | Bereit zum gemeinsamen Spielen |
| `worlds.3_differences_game_or` | 3 differences in game or mods | 3 Unterschiede bei Spiel oder Mods |
| `worlds.n_playing_w` | {n} is playing {w} | {n} spielt {w} |
| `worlds.since_m` | since {m} | seit {m} |
| `worlds.join_game_or_wait` | Join that game, or wait until {n} is done before you open it. | Tritt dem Spiel bei oder warte, bis {n} fertig ist, bevor du die Welt öffnest. |
| `worlds.show_world` | Show world | Welt zeigen |
| `worlds.c_worlds_being_played` | {c} worlds are being played right now | Gerade werden {c} Welten gespielt |
| `worlds.join_one_these_games` | Join one of these games, or wait until it’s done before you open that world. | Tritt einem dieser Spiele bei oder warte, bis es vorbei ist, bevor du die Welt öffnest. |
| `worlds.n_pc_stopped_responding` | {n}’s PC stopped responding {m} ago | {n}s PC antwortet seit {m} nicht mehr |
| `worlds.pc_may_have_crashed` | The PC may have crashed or lost its connection. If {n} is done, you can take over and continue from the last save. Otherwise the world is free again in {m}. | Vielleicht ist der PC abgestürzt oder offline. Wenn {n} fertig ist, kannst du übernehmen und beim letzten Speicherstand weitermachen. Sonst ist die Welt in {m} wieder frei. |
| `worlds.take_over` | Take over… | Übernehmen … |

#### Bars in the window (news)

| Key | EN | DE |
|---|---|---|
| `news.new_flower_hill_game` | New Flower Hill game started. | Neues Spiel auf Flower Hill begonnen. |
| `news.earlier_world_w_still` | Your earlier world “{w}” is still under {load}. | Deine frühere Welt „{w}“ findest du weiter unter {load}. |
| `news.show` | Show it | Zeigen |
| `news.joined_c` | You joined {c}. | Du bist {c} beigetreten. |
| `news.getting_3_worlds` | Getting 3 worlds… | 3 Welten werden geholt … |
| `news.can_close_window_they` | You can close this window; they keep arriving in the background. | Du kannst das Fenster schließen; sie kommen im Hintergrund weiter an. |
| `news.all_3_worlds_game` | All 3 worlds are in your game. | Alle 3 Welten sind in deinem Spiel. |
| `news.find_them_dirt_town` | Find them in Dirt Town on Flower Hill and Valley, under {load}. | Du findest sie in Dirt Town bei Flower Hill und Valley unter {load}. |
| `news.crew_continues_n_version` | The crew continues with {n}’s version of {w}. | Die Crew spielt mit {n}s Version von {w} weiter. |
| `news.other_one_stays_as` | The other one stays as “{c}”. Anyone in the crew can still choose it later. | Die andere bleibt als „{c}“ erhalten. Jeder in der Crew kann sie später noch wählen. |
| `news.crew_now_continues_n` | The crew now continues with {n}’s version. | Die Crew spielt jetzt mit {n}s Version weiter. |
| `news.version_left_kept_as` | The version you left is kept as a copy too, so nothing is lost. | Die bisherige Version bleibt ebenfalls als Kopie erhalten, es geht nichts verloren. |
| `news.two_versions_w` | Two versions of {w}. | Zwei Versionen von {w}. |
| `news.ben_anna_each_played` | Ben and Anna each played their own copy. | Ben und Anna haben jeweils ihre eigene Kopie gespielt. |
| `news.anyone_crew_can_choose` | Anyone in the crew can choose which one continues; the other is kept. | Jeder in der Crew kann wählen, mit welcher es weitergeht; die andere bleibt erhalten. |
| `news.choose_version` | Choose a version | Version wählen |
| `news.game_mode_has_no` | Game Mode has no tray. | Im Spielmodus gibt es keinen Infobereich. |
| `news.sharing_runs_background_while` | Sharing runs in the background while you play other games; news shows here when you open the app. | Das Teilen läuft im Hintergrund weiter, während du andere Spiele spielst; Neuigkeiten siehst du hier, wenn du die App öffnest. |
| `news.shared_c` | Shared with {c}. | Mit {c} geteilt. |
| `news.friends_get_within_5` | Friends get it within 5 minutes. | Deine Freunde bekommen sie innerhalb von 5 Minuten. |
| `news.w_yours_play_now` | {w} is yours to play now. | {w} kannst du jetzt spielen. |
| `news.continue_from_anna_last` | You continue from Anna’s last save. In the game: Valley → {load} → {row}. If Anna’s PC comes back with newer play, the crew picks one version. | Du machst bei Annas letztem Speicherstand weiter. Im Spiel: Valley → {load} → {row}. Meldet sich Annas PC mit neuerem Spielstand zurück, wählt die Crew eine Version. |
| `news.n_no_longer_crew` | {n} is no longer in the crew. | {n} ist nicht mehr in der Crew. |
| `news.ben_pc_can_t` | Ben’s PC can’t send or receive the crew’s worlds any more. Worlds already on it stay there. | Bens PC kann die Welten der Crew nicht mehr senden oder empfangen. Welten, die schon dort sind, bleiben dort. |
| `news.n_now_manager` | {n} is now a manager. | {n} verwaltet die Crew jetzt mit. |
| `news.n_can_now_remove` | {n} can now remove members, make a new invite link and make others managers. | {n} kann jetzt Mitglieder entfernen, einen neuen Einladungslink erstellen und andere zur Verwaltung hinzufügen. |
| `news.new_invite_link_made` | New invite link made. | Neuer Einladungslink erstellt. |
| `news.send_everyone_crew_each` | Send it to everyone in the crew: each of them opens it once to keep sharing. | Schick ihn allen in der Crew: Alle müssen ihn einmal öffnen, um weiter zu teilen. |
| `news.old_link_no_longer` | The old link no longer works. Everyone who already joined stays in the crew. | Der alte Link funktioniert nicht mehr. Wer schon beigetreten ist, bleibt in der Crew. |

#### World details

| Key | EN | DE |
|---|---|---|
| `detail.anna_playing_world_just` | Anna is playing this world, and you just opened it too. | Anna spielt diese Welt, und du hast sie gerade auch geöffnet. |
| `detail.go_back_game_main` | Go back to the game’s main menu before it saves (within 5 minutes), and there won’t be two versions. Or join Anna’s game instead. | Geh zurück ins Hauptmenü, bevor das Spiel speichert (innerhalb von 5 Minuten), dann entstehen keine zwei Versionen. Oder tritt stattdessen Annas Spiel bei. |
| `detail.n_playing_world` | {n} is playing this world | {n} spielt diese Welt |
| `detail.if_open_too_there` | If you open it too, there will be two versions and the crew has to pick one. Join that game, or wait until {n} is done. | Wenn du sie auch öffnest, entstehen zwei Versionen und die Crew muss eine wählen. Tritt dem Spiel bei oder warte, bis {n} fertig ist. |
| `detail.world_name` | World name | Name der Welt |
| `detail.name_world_e_g` | Name this world, e.g. “with Anna & Ben” | Gib der Welt einen Namen, z. B. „mit Anna & Ben“ |
| `detail.save` | Save | Speichern |
| `detail.cancel` | Cancel | Abbrechen |
| `detail.only_app_crew_game` | Only for this app and your crew. The game itself shows no names. | Nur für diese App und deine Crew. Das Spiel selbst zeigt keine Namen. |
| `detail.rename` | Rename | Umbenennen |
| `detail.suggested_name_choose_rename` | Suggested name · choose Rename to change it | Vorgeschlagener Name · mit „Umbenennen“ änderst du ihn |
| `detail.added_version_d_as` | Added the version of {d} as a new save. | Die Version vom {d} ist jetzt ein neuer Speicherstand. |
| `detail.game_load_row_row` | In the game: {s} → {load} → the row “{row}”. Your current world is unchanged. | Im Spiel: {s} → {load} → die Zeile „{row}“. Deine aktuelle Welt bleibt unverändert. |
| `detail.crew_chose_other_version` | The crew chose the other version | Die Crew hat die andere Version gewählt |
| `detail.n_version_kept_as` | This is {n}’s version, kept as a copy. Anyone in the crew can still make it the one that continues. | Das ist {n}s Version, als Kopie behalten. Jeder in der Crew kann noch festlegen, dass mit ihr weitergespielt wird. |
| `detail.continue_version_instead` | Continue with this version instead… | Stattdessen mit dieser Version weiterspielen … |
| `detail.find_game` | Find it in the game | So findest du sie im Spiel |
| `detail.row` | this row | diese Zeile |
| `detail.row_as_game_shows` | The row as the game shows it | Die Zeile, wie das Spiel sie zeigt |
| `detail.saved` | saved | gespeichert |
| `detail.shared_c` | Shared with {c} | Mit {c} geteilt |
| `detail.after_each_save_friends` | After each save, friends get the newest version. | Nach jedem Speichern bekommen deine Freunde die neueste Version. |
| `detail.shared_since_d` | Shared since {d}. | Geteilt seit {d} |
| `detail.stop_sharing` | Stop sharing | Nicht mehr teilen |
| `detail.share_so_friends_can` | Share it so friends can continue it. They get the newest version after each save. | Teile sie, damit deine Freunde weiterspielen können. Sie bekommen nach jedem Speichern die neueste Version. |
| `detail.share_crew` | Share with crew | Mit der Crew teilen |
| `detail.create_or_join_crew` | Create or join a crew to share it with friends. | Erstell eine Crew oder tritt einer bei, um sie mit Freunden zu teilen. |
| `detail.missing_here` | missing here | fehlt hier |
| `detail.other_version_here` | other version here | andere Version hier |
| `detail.pc_has_v` | this PC has {v} | dieser PC hat {v} |
| `detail.last_played` | Last played | Zuletzt gespielt |
| `detail.when` | When | Wann |
| `detail.by` | By | Wer |
| `detail.play_time` | Play time | Spielzeit |
| `detail.game_version` | Game version | Spielversion |
| `detail.mods` | Mods | Mods |
| `detail.pc` | On this PC | Auf diesem PC |
| `detail.crew` | In the crew | In der Crew |
| `detail.current` | Current | Aktuell |
| `detail.play_version_again` | Play this version again | Diese Version wieder spielen |
| `detail.play_time_p` | play time {p} | Spielzeit {p} |
| `detail.earlier_versions` | Earlier versions | Frühere Versionen |
| `detail.one_each_time_was` | One for each time it was played: the game’s own backups on this PC. Playing one again adds it as a new save; nothing is overwritten. | Eine für jedes Mal, das gespielt wurde: die Sicherungen des Spiels auf diesem PC. Spielst du eine wieder, kommt sie als neuer Speicherstand dazu; nichts wird überschrieben. |
| `detail.one_each_time_was_2` | One for each time it was played: the game’s own backups on this PC, and the crew’s last 5. Playing one again adds it as a new save; nothing is overwritten. | Eine für jedes Mal, das gespielt wurde: die Sicherungen des Spiels auf diesem PC und die letzten 5 der Crew. Spielst du eine wieder, kommt sie als neuer Speicherstand dazu; nichts wird überschrieben. |
| `detail.pc_doesn_t_have` | This PC doesn’t have {m}. | Auf diesem PC fehlt {m}. |
| `detail.river_crossing_was_last` | River crossing was last played with it. If you open it with “{host}” without the mod, its Big Excavator machines are left out while you play (they come back when someone plays with the mod), and friends who have it can’t join you. | Die Flussquerung wurde zuletzt damit gespielt. Öffnest du sie ohne den Mod mit „{host}“, fehlen beim Spielen ihre Big-Excavator-Maschinen (sie kommen zurück, sobald jemand mit dem Mod spielt), und Freunde mit dem Mod können dir nicht beitreten. |
| `detail.m_different_version` | Your {m} is a different version. | Dein {m} ist eine andere Version. |
| `detail.river_crossing_was_last_2` | River crossing was last played with Ben’s Road Kit, which differs from yours. If the game sees them as different, friends can’t join you. Get the newest one from the Workshop, or ask Ben which version he has. | Die Flussquerung wurde zuletzt mit Bens Road Kit gespielt, und das unterscheidet sich von deinem. Sieht das Spiel sie als verschieden an, können Freunde dir nicht beitreten. Hol dir die neueste Version aus dem Workshop oder frag Ben, welche er hat. |
| `detail.ben_saved_world_game` | Ben saved this world with game version {v}. | Ben hat diese Welt mit Spielversion {v} gespeichert. |
| `detail.pc_has_v_which` | This PC has {v}, which can’t open it. Update Dirt Town in Steam; until then your game shows the version from {d}. | Dieser PC hat {v} und kann sie nicht öffnen. Aktualisiere Dirt Town in Steam; bis dahin zeigt dein Spiel die Version vom {d}. |

#### First start and joining without a crew

| Key | EN | DE |
|---|---|---|
| `first.welcome` | Welcome | Willkommen |
| `first.dirt_town_v_found` | Dirt Town {v} found | Dirt Town {v} gefunden |
| `first.steam_account` | Steam account {a} | Steam-Konto {a} |
| `first.no_saves_yet` | no saves yet | noch keine Speicherstände |
| `first.c_worlds_2_sites` | {c} worlds on 2 sites | {c} Welten auf 2 Karten |
| `first.play_worlds_friends` | Play your worlds with friends | Spiel deine Welten mit Freunden |
| `first.crew_group_friends_who` | A crew is a group of friends who share worlds: whoever played last sends the world, and everyone else can continue it. | Eine Crew ist eine Gruppe von Freunden, die Welten teilen: Wer zuletzt gespielt hat, schickt die Welt, und alle anderen können weiterspielen. |
| `first.start_crew` | Start a crew | Eine Crew gründen |
| `first.choose_where_worlds_stored` | You choose where the worlds are stored. Your friends need nothing but your invite link. | Du wählst, wo die Welten gespeichert werden. Deine Freunde brauchen nur deinen Einladungslink. |
| `first.create_crew` | Create a crew | Crew erstellen |
| `first.join_friend_crew` | Join a friend’s crew | Der Crew eines Freundes beitreten |
| `first.opened_link_nothing_happened` | Opened the link and nothing happened? Paste it here. | Link geöffnet und nichts ist passiert? Füg ihn hier ein. |
| `first.paste_invite_link` | Paste the invite link | Einladungslink einfügen |
| `first.invite_link` | Invite link | Einladungslink |
| `first.join` | Join | Beitreten |
| `first.worlds` | Your worlds | Deine Welten |
| `first.no_dirt_town_saves` | No Dirt Town saves on this PC yet. Worlds from a crew appear here once you join. | Auf diesem PC gibt es noch keine Speicherstände von Dirt Town. Welten einer Crew erscheinen hier, sobald du beitrittst. |
| `first.worlds_pc` | Your worlds on this PC | Deine Welten auf diesem PC |
| `first.app_keeps_them_findable` | The app keeps them findable and keeps their earlier versions, with or without a crew. | Die App hält sie auffindbar und bewahrt ihre früheren Versionen, mit oder ohne Crew. |

#### Crew

| Key | EN | DE |
|---|---|---|
| `crew.c_members` | {c} members | {c} Mitglieder |
| `crew.3_shared_worlds` | 3 shared worlds | 3 geteilte Welten |
| `crew.stored` | stored in {s} | gespeichert in {s} |
| `crew.everyone_seen_last_14` | Everyone seen in the last 14 days has game version {v} and the same mods: {m}. | Alle, die in den letzten 14 Tagen da waren, haben Spielversion {v} und dieselben Mods: {m}. |
| `crew.not_ready_play_together` | Not ready to play together yet | Noch nicht bereit zum gemeinsamen Spielen |
| `crew.game_only_lets_play` | The game only lets you play together when everyone has the same game version and mods. | Das Spiel lässt euch nur zusammen spielen, wenn alle dieselbe Spielversion und dieselben Mods haben. |
| `crew.onedrive_single_member_can` | With OneDrive, a single member can’t be removed. Make a new link instead: everyone else opens it once to stay in the crew. | Mit OneDrive lässt sich kein einzelnes Mitglied entfernen. Erstell stattdessen einen neuen Link: Alle anderen öffnen ihn einmal, um in der Crew zu bleiben. |
| `crew.managers_can_remove_members` | Managers can remove members, make a new invite link and make others managers. | Wer die Crew verwaltet, kann Mitglieder entfernen, einen neuen Einladungslink erstellen und andere zur Verwaltung hinzufügen. |
| `crew.managed_by_names_ask` | Managed by {names}. Ask them to remove a member or make a new invite link. | Verwaltet von {names}. Frag dort nach, wenn jemand entfernt oder ein neuer Einladungslink erstellt werden soll. |
| `crew.members` | Members | Mitglieder |
| `crew.different_version` | (different version) | (andere Version) |
| `crew.update_waiting_steam` | update waiting in Steam | Update wartet in Steam |
| `crew.n` | You ({n}) | Du ({n}) |
| `crew.created_crew` | created the crew | hat die Crew erstellt |
| `crew.manager` | Manager | Verwaltung |
| `crew.make_manager` | Make manager… | Zur Verwaltung hinzufügen … |
| `crew.remove` | Remove… | Entfernen … |
| `crew.pc` | This PC | Dieser PC |
| `crew.game_v` | Game {v} | Spiel {v} |
| `crew.mods_m` | Mods: {m} | Mods: {m} |
| `crew.online` | Online | Online |
| `crew.green_online_purple_playing` | Green: online. Purple: playing a crew world. Grey: offline. | Grün: online. Lila: spielt eine Crew-Welt. Grau: offline. |
| `crew.invite_friends` | Invite friends | Freunde einladen |
| `crew.copy_invite` | Copy invite | Einladung kopieren |
| `crew.paste_discord_or_steam` | Paste it in your Discord or Steam chat; friends need no account. Anyone with this link can join and play the crew’s worlds. | Füg ihn in deinen Discord- oder Steam-Chat ein; deine Freunde brauchen kein Konto. Wer den Link hat, kann beitreten und die Welten der Crew spielen. |
| `crew.make_new_link` | Make a new link… | Neuen Link erstellen … |
| `crew.onedrive_everyone_has_open` | With OneDrive, everyone has to open the new link once. | Mit OneDrive müssen alle den neuen Link einmal öffnen. |
| `crew.only_link_changes_members` | Only the link changes; members stay connected. | Nur der Link ändert sich; die Mitglieder bleiben verbunden. |
| `crew.where_worlds_stored` | Where the worlds are stored | Wo die Welten gespeichert sind |
| `crew.u_used` | {u} used | {u} belegt |
| `crew.its_own_folder` | in its own folder | in einem eigenen Ordner |
| `crew.free_plan` | free plan | kostenloser Tarif |
| `crew.each_world_keeps_its` | each world keeps its last 5 versions here | jede Welt behält hier ihre letzten 5 Versionen |
| `crew.set_up_by` | Set up by you | Von dir eingerichtet |
| `crew.set_up_by_paul` | Set up by Paul | Eingerichtet von Paul |
| `crew.last_seen_today_11` | Last seen today, 11:05 | Zuletzt gesehen heute, 11:05 |
| `crew.pc_stopped_responding_m` | PC stopped responding {m} ago | PC antwortet seit {m} nicht mehr |
| `crew.playing_w` | Playing {w} | Spielt {w} |
| `crew.windows_pc` | Windows PC | Windows-PC |
| `crew.last_seen_yesterday_22` | Last seen yesterday, 22:40 | Zuletzt gesehen gestern, 22:40 |
| `crew.steam_deck` | Steam Deck | Steam Deck |
| `crew.last_seen_3_days` | Last seen 3 days ago | Zuletzt gesehen vor 3 Tagen |
| `crew.linux_pc` | Linux PC | Linux-PC |
| `crew.last_seen_6_days` | Last seen 6 days ago | Zuletzt gesehen vor 6 Tagen |
| `crew.game_update_waiting_steam` | game update waiting in Steam | Spiel-Update wartet in Steam |
| `crew.open_steam` | Open in Steam | In Steam öffnen |
| `crew.no_big_excavator` | no Big Excavator | kein Big Excavator |
| `crew.open_workshop_page` | Open Workshop page | Workshop-Seite öffnen |
| `crew.different_version_road_kit` | different version of Road Kit | andere Version von Road Kit |

#### Create a crew

| Key | EN | DE |
|---|---|---|
| `create.own_cloudflare_account` | Your own Cloudflare account | Dein eigenes Cloudflare-Konto |
| `create.free_about_5_minutes` | Free, about 5 minutes to set up. A small storage place made just for your crew. You can remove single members later. | Kostenlos, in etwa 5 Minuten eingerichtet. Ein kleiner Speicher nur für deine Crew. Einzelne Mitglieder kannst du später entfernen. |
| `create.need_free_cloudflare_account` | You need: a free Cloudflare account (e-mail address only, no payment card). | Du brauchst: ein kostenloses Cloudflare-Konto (nur E-Mail-Adresse, keine Zahlungskarte). |
| `create.onedrive` | OneDrive | OneDrive |
| `create.uses_folder_its_own` | Uses a folder of its own in your OneDrive and counts against its space. The app can’t see your other files. | Nutzt einen eigenen Ordner in deinem OneDrive und zählt zu dessen Speicherplatz. Deine anderen Dateien sieht die App nicht. |
| `create.removing_member_means_everyone` | Removing a member means everyone joins again. | Ein Mitglied zu entfernen heißt, dass alle neu beitreten. |
| `create.need_microsoft_account` | You need: a Microsoft account. | Du brauchst: ein Microsoft-Konto. |
| `create.dropbox` | Dropbox | Dropbox |
| `create.uses_folder_its_own_2` | Uses a folder of its own in your Dropbox and counts against its space. | Nutzt einen eigenen Ordner in deiner Dropbox und zählt zu deren Speicherplatz. |
| `create.need_dropbox_account` | You need: a Dropbox account. | Du brauchst: ein Dropbox-Konto. |
| `create.google_drive` | Google Drive | Google Drive |
| `create.uses_files_its_own` | Uses files of its own in your Google Drive and counts against its space. | Nutzt eigene Dateien in deinem Google Drive und zählt zu dessen Speicherplatz. |
| `create.need_google_account` | You need: a Google account. | Du brauchst: ein Google-Konto. |
| `create.where` | Where | Wo |
| `create.set_up` | Set up | Einrichten |
| `create.name` | Name | Name |
| `create.invite` | Invite | Einladen |
| `create.next` | Next | Weiter |
| `create.set_up_storage` | Set up storage | Speicher einrichten |
| `create.next_when_done` | Next (when done) | Weiter (wenn fertig) |
| `create.create_crew` | Create crew | Crew erstellen |
| `create.back` | Back | Zurück |
| `create.where_should_crew_worlds` | Where should the crew’s worlds be stored? | Wo sollen die Welten der Crew gespeichert werden? |
| `create.only_need_account_there` | Only you need an account there. Your friends need nothing: they open your invite link. | Nur du brauchst dort ein Konto. Deine Freunde brauchen nichts: Sie öffnen deinen Einladungslink. |
| `create.recommended` | Recommended | Empfohlen |
| `create.1_3_create_free` | 1 of 3 · Create a free Cloudflare account | 1 von 3 · Kostenloses Cloudflare-Konto erstellen |
| `create.cloudflare_will_hold_crew` | Cloudflare will hold your crew’s worlds. The free plan is enough. You only need an e-mail address. | Cloudflare speichert die Welten deiner Crew. Der kostenlose Tarif reicht. Du brauchst nur eine E-Mail-Adresse. |
| `create.open_cloudflare_sign_up` | Open Cloudflare sign-up | Cloudflare-Anmeldung öffnen |
| `create.come_back_here_after` | Come back here after you’ve confirmed your e-mail address. Already have an account? Choose Next. | Komm hierher zurück, wenn du deine E-Mail-Adresse bestätigt hast. Du hast schon ein Konto? Dann wähl „Weiter“. |
| `create.2_3_create_key` | 2 of 3 · Create a key for this app | 2 von 3 · Schlüssel für diese App erstellen |
| `create.key_lets_app_set` | The key lets this app set up your crew’s storage. The page opens with the right permissions already filled in. | Mit dem Schlüssel richtet diese App den Speicher deiner Crew ein. Die Seite öffnet sich mit den richtigen Berechtigungen schon ausgefüllt. |
| `create.sign_cloudflare_if_asks` | Sign in to Cloudflare if it asks. | Melde dich bei Cloudflare an, falls es danach fragt. |
| `create.at_bottom_page_choose` | At the bottom of the page, choose <b>Continue to summary</b>, then <b>Create token</b>. | Wähl unten auf der Seite <b>Continue to summary</b> und dann <b>Create token</b>. |
| `create.copy_token_shows_then` | Copy the token it shows, then come back here. | Kopier den angezeigten Token und komm dann hierher zurück. |
| `create.open_token_page` | Open the token page | Token-Seite öffnen |
| `create.3_3_paste_token` | 3 of 3 · Paste the token | 3 von 3 · Token einfügen |
| `create.token_from_cloudflare` | Token from Cloudflare | Token von Cloudflare |
| `create.stays_pc_so_app` | It stays on this PC, so the app can update your crew’s storage later. Your friends never see it. | Er bleibt auf diesem PC, damit die App den Speicher deiner Crew später aktualisieren kann. Deine Freunde sehen ihn nie. |
| `create.setting_up_crew_storage` | Setting up your crew’s storage… | Der Speicher deiner Crew wird eingerichtet … |
| `create.about_two_thirds_done` | About two thirds done | Etwa zwei Drittel erledigt |
| `create.token_accepted` | Token accepted | Token angenommen |
| `create.storage_created_cloudflare_account` | Storage created in your Cloudflare account | Speicher in deinem Cloudflare-Konto erstellt |
| `create.turning_its_web_address` | Turning on its web address | Webadresse wird eingeschaltet |
| `create.making_first_invite_link` | Making your first invite link | Dein erster Einladungslink wird erstellt |
| `create.takes_about_minute` | This takes about a minute. | Das dauert etwa eine Minute. |
| `create.sign` | Sign in to {s} | Bei {s} anmelden |
| `create.app_gets_folder_its` | The app gets a folder of its own in your {s} and can’t see your other files. Through the invite, friends reach only that folder. | Die App bekommt einen eigenen Ordner in deinem {s} und sieht deine anderen Dateien nicht. Über die Einladung erreichen deine Freunde nur diesen Ordner. |
| `create.signed` | Signed in. | Angemeldet. |
| `create.crew_folder_ready_apps` | The crew’s folder is ready: {s} › Apps › Dirt Town Sync. | Der Ordner der Crew ist bereit: {s} › Apps › Dirt Town Sync. |
| `create.sign_2` | Sign in with {a} | Mit {a} anmelden |
| `create.browser_opens_come_back` | Your browser opens; come back here when it says you’re done. | Dein Browser öffnet sich; komm hierher zurück, wenn er meldet, dass du fertig bist. |
| `create.name_crew` | Name your crew | Gib deiner Crew einen Namen |
| `create.crew_name` | Crew name | Name der Crew |
| `create.friends_see_name_when` | Friends see this name when they open your invite. | Deine Freunde sehen diesen Namen, wenn sie deine Einladung öffnen. |
| `create.sunday_diggers_ready` | Sunday Diggers is ready. | Sunday Diggers ist bereit. |
| `create.worlds_stored` | Worlds are stored in your {s}. | Die Welten werden in deinem {s} gespeichert. |
| `create.invite_friends` | Invite your friends | Lade deine Freunde ein |
| `create.paste_discord_or_steam` | Paste it in your Discord or Steam chat. Friends open it; if they don’t have the app yet, the page offers the download. They don’t need any account. | Füg ihn in deinen Discord- oder Steam-Chat ein. Deine Freunde öffnen ihn; wer die App noch nicht hat, bekommt dort den Download. Ein Konto brauchen sie nicht. |
| `create.keep_link_within_crew` | Keep the link within the crew. With {s}, a new link means everyone joins again, and a single member can’t be removed. | Gib den Link nur an die Crew weiter. Mit {s} heißt ein neuer Link, dass alle neu beitreten, und einzelne Mitglieder lassen sich nicht entfernen. |
| `create.share_worlds` | Share your worlds | Teile deine Welten |
| `create.shared_worlds_go_every` | Shared worlds go to every friend in the crew. You can change this later on each world. | Geteilte Welten gehen an alle Freunde in der Crew. Das kannst du später bei jeder Welt ändern. |
| `create.done` | Done | Fertig |
| `create.cloudflare_account` | Cloudflare account | Cloudflare-Konto |

#### Two versions

| Key | EN | DE |
|---|---|---|
| `fork.two_versions_w` | Two versions of {w} | Zwei Versionen von {w} |
| `fork.ben_anna_each_played` | Ben and Anna each played their own copy of the version from {d}. Choose which one the crew continues. | Ben und Anna haben jeweils ihre eigene Kopie der Version vom {d} gespielt. Wähl, mit welcher die Crew weiterspielt. |
| `fork.anyone_crew_can_choose` | Anyone in the crew can choose; the first choice counts and everyone sees it. The other version stays as a copy, and the crew can still switch to it later. | Jeder in der Crew kann wählen; die erste Wahl gilt und alle sehen sie. Die andere Version bleibt als Kopie erhalten, und die Crew kann später noch zu ihr wechseln. |
| `fork.both_started_from_d` | Both started from: {d} · {p} | Beide begannen bei: {d} · {p} |
| `fork.hosted_by_n` | hosted by {n} | gehostet von {n} |
| `fork.n_version` | {n}’s version | {n}s Version |
| `fork.saved` | Saved | Gespeichert |
| `fork.game` | Game | Spiel |
| `fork.n_version_kept_as` | {n}’s version is kept as “{c}”. | {n}s Version bleibt als „{c}“ erhalten. |
| `fork.continue_n` | Continue with {n}’s | Mit {n}s Version weiterspielen |
| `fork.version_continue` | Version to continue | Version zum Weiterspielen |
| `fork.game_v` | game {v} | Spiel {v} |
| `fork.other_version_kept_as` | The other version is kept as “{c}”. | Die andere Version bleibt als „{c}“ erhalten. |
| `fork.choose_version_above` | Choose a version above. | Wähl oben eine Version. |
| `fork.continue_chosen_version` | Continue with the chosen version | Mit der gewählten Version weiterspielen |

#### Settings

| Key | EN | DE |
|---|---|---|
| `settings.text` | On | Ein |
| `settings.off` | Off | Aus |
| `settings.deck` | Deck | Deck |
| `settings.pc` | PC | PC |
| `settings.saves_p` | Saves: {p} | Speicherstände: {p} |
| `settings.steam_account` | Steam account | Steam-Konto |
| `settings.account_last_played_d` | the account that last played on this {d} | das Konto, das zuletzt auf diesem {d} gespielt hat |
| `settings.game_language` | Game language | Sprache des Spiels |
| `settings.l_as_set_game` | {l}, as set in the game. Hints use the game’s own words, like “{load}”. | {l}, wie im Spiel eingestellt. Hinweise nutzen die Wörter des Spiels, etwa „{load}“. |
| `settings.german` | German | Deutsch |
| `settings.english` | English | Englisch |
| `settings.sharing` | Sharing | Teilen |
| `settings.keep_sharing_background` | Keep sharing in the background | Im Hintergrund weiter teilen |
| `settings.worlds_arrive_sent_while` | Worlds arrive and are sent while you play other games, even when this app is closed. | Welten kommen an und werden gesendet, während du andere Spiele spielst, auch wenn diese App geschlossen ist. |
| `settings.start_windows` | Start with Windows | Mit Windows starten |
| `settings.worlds_only_sent_received` | Worlds are only sent and received while the app runs. It waits in the system tray. | Welten werden nur gesendet und empfangen, solange die App läuft. Sie wartet im Infobereich. |
| `settings.share_new_games_crew` | Share new games with the crew automatically | Neue Spiele automatisch mit der Crew teilen |
| `settings.when_off_new_game` | When off, a new game stays on this {d} until you share it. | Wenn aus, bleibt ein neues Spiel auf diesem {d}, bis du es teilst. |
| `settings.crews` | Crews | Crews |
| `settings.open` | Open | Öffnen |
| `settings.leave_crew` | Leave crew… | Crew verlassen … |
| `settings.join_another_crew` | Join another crew | Einer weiteren Crew beitreten |
| `settings.create_another_crew` | Create another crew | Weitere Crew erstellen |
| `settings.about` | About | Über |
| `settings.not_made_by_makers` | not made by the makers of Dirt Town | nicht von den Machern von Dirt Town |
| `settings.check_updates` | Check for updates | Nach Updates suchen |

#### Tray menu (Windows)

| Key | EN | DE |
|---|---|---|
| `tray.receiving_p` | Receiving {p} % | Empfange · {p} % |
| `tray.3_differences` | 3 differences | 3 Unterschiede |
| `tray.game_or_mods` | in game or mods | bei Spiel oder Mods |
| `tray.open_worlds` | Open worlds | Welten öffnen |
| `tray.crew_status` | Crew status | Crew-Status |
| `tray.quit_stops_sharing` | Quit (stops sharing) | Beenden (Teilen stoppt) |

#### Dialogs

| Key | EN | DE |
|---|---|---|
| `dialog.play_version_d_again` | Play the version of {d} again? | Die Version vom {d} wieder spielen? |
| `dialog.app_adds_game_as` | The app adds it to the game as a new save. Your current world stays as it is, and nothing is overwritten. | Die App fügt sie dem Spiel als neuen Speicherstand hinzu. Deine aktuelle Welt bleibt, wie sie ist, und nichts wird überschrieben. |
| `dialog.afterwards_load_row_row` | Afterwards: {s} → {load} → the row “{row}” (play time {p}). | Danach: {s} → {load} → die Zeile „{row}“ (Spielzeit {p}). |
| `dialog.add_as_new_save` | Add as new save | Als neuen Speicherstand hinzufügen |
| `dialog.stop_sharing_w` | Stop sharing {w}? | {w} nicht mehr teilen? |
| `dialog.friends_keep_copy_they` | Friends keep the copy they have but get no newer saves from you. The world stays in your game. | Deine Freunde behalten ihre Kopie, bekommen aber keine neueren Speicherstände mehr von dir. Die Welt bleibt in deinem Spiel. |
| `dialog.make_new_invite_link` | Make a new invite link? | Neuen Einladungslink erstellen? |
| `dialog.current_link_stops_working` | The current link stops working at once. With OneDrive the link carries access to your folder, so everyone in the crew has to open the new link once to keep sharing. | Der jetzige Link funktioniert sofort nicht mehr. Mit OneDrive enthält der Link den Zugang zu deinem Ordner, deshalb müssen alle in der Crew den neuen Link einmal öffnen, um weiter zu teilen. |
| `dialog.current_link_stops_working_2` | The current link stops working at once. Everyone who already joined stays in the crew and keeps sharing. | Der jetzige Link funktioniert sofort nicht mehr. Wer schon beigetreten ist, bleibt in der Crew und teilt weiter. |
| `dialog.do_if_link_reached` | Do this if the link reached someone who shouldn’t have it. | Mach das, wenn der Link bei jemandem gelandet ist, der ihn nicht haben soll. |
| `dialog.make_new_link` | Make a new link | Neuen Link erstellen |
| `dialog.remove_n_from_crew` | Remove {n} from the crew? | {n} aus der Crew entfernen? |
| `dialog.n_pc_can_no` | {n}’s PC can no longer send or receive the crew’s worlds. Worlds already on it stay there. | {n}s PC kann die Welten der Crew nicht mehr senden oder empfangen. Welten, die schon dort sind, bleiben dort. |
| `dialog.come_back_n_needs` | To come back, {n} needs a new invite from you. | Um zurückzukommen, braucht {n} eine neue Einladung von dir. |
| `dialog.remove` | Remove | Entfernen |
| `dialog.make_n_manager` | Make {n} a manager? | {n} zur Verwaltung hinzufügen? |
| `dialog.managers_can_remove_members` | Managers can remove members, make a new invite link and make others managers. With more than one manager, the crew keeps working if one of their PCs is lost. | Wer die Crew verwaltet, kann Mitglieder entfernen, einen neuen Einladungslink erstellen und andere zur Verwaltung hinzufügen. Verwalten mehrere die Crew, funktioniert sie weiter, auch wenn ein PC verloren geht. |
| `dialog.make_manager` | Make manager | Zur Verwaltung hinzufügen |
| `dialog.take_over_w` | Take over {w}? | {w} übernehmen? |
| `dialog.do_only_if_anna` | Do this only if Anna isn’t playing any more. You continue from Anna’s last save; anything played after it stays on Anna’s PC. | Mach das nur, wenn Anna nicht mehr spielt. Du machst bei Annas letztem Speicherstand weiter; was danach gespielt wurde, bleibt auf Annas PC. |
| `dialog.if_pc_comes_back` | If that PC comes back and sends newer play, the crew gets two versions and picks one. Nothing is lost. | Meldet sich der PC zurück und schickt einen neueren Spielstand, hat die Crew zwei Versionen und wählt eine. Es geht nichts verloren. |
| `dialog.take_over` | Take over | Übernehmen |
| `dialog.continue_n_version_instead` | Continue with {n}’s version instead? | Stattdessen mit {n}s Version weiterspielen? |
| `dialog.everyone_crew_gets_n` | Everyone in the crew gets {n}’s version as the one that continues. The version the crew plays now is kept as a copy. | Alle in der Crew bekommen {n}s Version als die, mit der es weitergeht. Die Version, die die Crew jetzt spielt, bleibt als Kopie erhalten. |
| `dialog.continue_version` | Continue with this version | Mit dieser Version weiterspielen |
| `dialog.join_n_crew` | Join {n}’s crew? | {n}s Crew beitreten? |
| `dialog.3_worlds` | 3 worlds | 3 Welten |
| `dialog.crew_worlds_arrive_game` | The crew’s worlds arrive in your game, and your saves of them go back to the crew. You don’t need an account. | Die Welten der Crew kommen in dein Spiel, und deine Speicherstände davon gehen zurück an die Crew. Ein Konto brauchst du nicht. |
| `dialog.own_worlds_stay_private` | Your own worlds stay private until you share them. The worlds are stored in {s}. | Deine eigenen Welten bleiben privat, bis du sie teilst. Die Welten werden in {s} gespeichert. |
| `dialog.join_crew` | Join crew | Crew beitreten |

#### Notifications and short messages

| Key | EN | DE |
|---|---|---|
| `toast.close_notification` | Close notification | Benachrichtigung schließen |
| `toast.opening_workshop_page_steam` | Opening the Workshop page in Steam… | Die Workshop-Seite wird in Steam geöffnet … |
| `toast.opening_dirt_town_steam` | Opening Dirt Town in your Steam library… | Dirt Town wird in deiner Steam-Bibliothek geöffnet … |
| `toast.invite_link_copied_paste` | Invite link copied. Paste it in your Discord or Steam chat. | Einladungslink kopiert. Füg ihn in deinen Discord- oder Steam-Chat ein. |
| `toast.page_opened_browser` | The page opened in your browser. | Die Seite wurde in deinem Browser geöffnet. |
| `toast.real_app_asks_first` | In the real app this asks first, then removes the crew from this PC. Your worlds stay in the game. | In der echten App kommt erst eine Rückfrage, dann wird die Crew von diesem PC entfernt. Deine Welten bleiben im Spiel. |
| `toast.dirt_town_sync_up` | Dirt Town Sync is up to date. | Dirt Town Sync ist aktuell. |
| `toast.real_app_app_quits` | In the real app the app quits here. | In der echten App wird sie hier beendet. |
| `toast.just_opened_too_go` | You just opened it too. Go back to the main menu before the game saves, or there will be two versions. | Du hast sie gerade auch geöffnet. Geh zurück ins Hauptmenü, bevor das Spiel speichert, sonst entstehen zwei Versionen. |
| `toast.before_play_w` | Before you play {w} | Bevor du {w} spielst |
| `toast.big_excavator_missing_pc` | Big Excavator is missing on this PC. The world was last played with it. | Auf diesem PC fehlt Big Excavator. Die Welt wurde zuletzt damit gespielt. |
| `toast.new_flower_hill_game` | New Flower Hill game started | Neues Spiel auf Flower Hill begonnen |

#### Steam Deck button hints

| Key | EN | DE |
|---|---|---|
| `deck.select` | Select | Auswählen |


## 13. Open points

From `docs/design.md` → "To verify before the specification", and points this spec had to assume. Each names what depends on it.

**In the game**
1. A save loads on another Steam account (in-game test 7). Must pass before anyone else relies on the app; blocks the first crew release.
2. Whose credits and machines apply when a friend hosts your world (test 8). Affects only explanatory texts; none yet.
3. Who played together: whether a joiner's log records the lobby it joined (`steam: lobby … ` on the joiner's side). Until confirmed, `members/*.json` `lobby` and versions' `with` stay null and every "with …" text is left out (prototype `together=host`).
4. Byte order of the save header (assumed little-endian, §4.2); the exact format of backup names (`<slot>-<date>-<time>.save`, assumed `yyyymmdd-hhmmss`, §4.4).
5. Where `dirttown.log`, `settings.machine.toml` and `mods\` live (assumed `%APPDATA%\Dirt Town\` and the game install, §4.5–4.6), and the values of `language` other than `de`.
6. The game's "Laden" row for saves a day or older (assumed `VOR <d> TAGEN`), and the English game's list words (`SITE`, `SAVED · SIZE · PLAY TIME`, `JUST NOW`, `<m> MIN AGO`, `<h> H AGO`); whether sizes round to nearest or down; whether "saved … ago" is the file's modification time (§4.7).
7. Whether and when the game prunes `backup\` (`docs/design.md` → Keeping every save).
8. Placing a slot while the game is in the main menu: listed after one visit to a site and back (test 4); the exact "safe" condition in §4.3 relies on the `main menu` log line.
9. The site check before placing (§6.3: a slot of the same site exists or existed) stands in for a real check that the game has the site.

**Outside the game**
10. Cloudflare's token page accepts permissions pre-filled from a link (§10.6); otherwise the token step lists the permissions to tick.
11. Durable Objects free-plan limits at build time (5 GB per account, 2 MB per value).
12. Google's review requirements for `drive.file` in a public app.
13. Microsoft refresh-token lifetime and rotation for a public client used from several PCs (the drive invite carries the creator's refresh token, §7).
14. Whether each provider's terms permit handing app-folder access to others.

**On the Steam Deck**
15. WebKitGTK rendering and speed; the `dirttown-sync://` handler from an AppImage; the systemd user service surviving SteamOS updates; whether news can reach Steam's own notifications; whether "Add to Steam" can write `shortcuts.vdf` safely (§11).

**Assumed by this spec, to be confirmed**
16. Renaming a shared world: the design's `world.json` is write-once, so names travel as `worlds/<world>/name/<time>-<device>.json`, newest wins (§5.2).
17. Every member can copy the crew's current invite link (`GET /v1/invite`, §5.3); only managers can renew it.
18. A manager can remove another manager, but not the last one; there is no "step down" in v1's UI (the API allows a manager to remove their own role only by leaving).
19. Clock skew: claims are judged by the reader's clock with 2 min tolerance (§6.4); a device whose clock is off by more than that can be shown as "stopped responding" too early.
20. Difference lines compare each member with the most common value among members seen in 14 days, ties broken by this PC (§6.9).
21. The mod or build warning notification fires on `save: loaded` of the affected world, not when the game starts (§6.10).
22. App language follows the system's display language; no setting in v1 (§3).
23. Setup secret: `docs/design.md` (Crew Worker) has the app set the crew code as a Worker secret. Because the join code is renewable and members hold their own keys, this spec stores only the join code's hash in the Durable Object and uses a one-time `SETUP_SECRET` to create the first manager key (§5.3). The design text should follow, or the spec changes back.

## 14. Visual style (design tokens)

Everything about colours, surfaces, type, borders, icons and motion lives here, as named tokens; the per-screen sections refer only to these names. **Current values:** the neutral Fluent look of `results/mockup/proto2.1.html`. **May be replaced:** a construction look (`results/mockup-site/proto1.html`, in progress) may replace these values once it is chosen; layout, sizes, order, texts and behaviour in §1–§12 stay as they are. If it replaces colours that texts name (the crew caption `crew.green_online_purple_playing`), those texts change with it.

### 14.1 Colour (light / dark)

| Token | Light | Dark | Used for |
|---|---|---|---|
| `surface.window` | gradient `#eeeeee` → `#e6eaee` (stand-in for the system Mica backdrop) | `#202020` → `#1d2226` | window background behind the navigation |
| `surface.layer` | `rgba(255,255,255,.62)` | `rgba(255,255,255,.035)` | content area, details column |
| `surface.card` | `#fbfbfb` | `#2b2b2b` | cards, rows, dialogs, notifications |
| `surface.card-alt` | `#f6f6f6` | `#262626` | dialog footer, invite field |
| `stroke.subtle` | `rgba(0,0,0,.075)` | `rgba(255,255,255,.07)` | card and row borders, separators |
| `stroke.strong` | `rgba(0,0,0,.14)` | `rgba(255,255,255,.14)` | dashed game-row box, badges, step circles |
| `control.fill` / `control.fill-hover` | `#fdfdfd` / `#f5f5f5` | `#2d2d2d` / `#323232` | buttons, inputs |
| `control.stroke` | `rgba(0,0,0,.1)` | `rgba(255,255,255,.09)` | button and input borders |
| `text.primary` / `text.secondary` / `text.tertiary` | `#1b1b1b` / `#5c5c5c` / `#868686` | `#ffffff` / `#cfcfcf` / `#9d9d9d` | body / captions / hints and placeholders |
| `fill.selected` | `rgba(0,0,0,.045)` | `rgba(255,255,255,.06)` | selected navigation item, mod tags |
| `accent` / `accent.hover` / `accent.on` / `accent.soft` | `#005fb8` / `#1a6fc0` / `#ffffff` / `rgba(0,95,184,.09)` | `#60cdff` / `#5ab8e6` / `#000000` / `rgba(96,205,255,.12)` | primary buttons, selection, focus on the Deck, "Manager" badge, progress |
| `state.ok` (fg / bg) | `#0f7b0f` / `#dff6dd` | `#6ccb5f` / `rgba(108,203,95,.14)` | up to date, success bars |
| `state.sync` | `#00727d` / `#d9f2f4` | `#5fd3e0` / `rgba(95,211,224,.13)` | sending, receiving |
| `state.wait` | `#8a5300` / `#fff4ce` | `#f2c94c` / `rgba(242,201,76,.13)` | waiting, differences, warnings, stopped responding |
| `state.play` | `#7a3db8` / `#efe3fb` | `#c9a6ff` / `rgba(201,166,255,.15)` | someone is playing |
| `state.local` | `#5c5c5c` / `#ececec` | `#c5c5c5` / `rgba(255,255,255,.08)` | only on this PC |
| `state.fork` | `#b4261a` / `#fde7e9` | `#ff99a4` / `rgba(255,153,164,.14)` | two versions |
| `state.you` | `accent` / `accent.soft` | same | you're playing, yours to play now |
| `presence.online` / `presence.playing` / `presence.offline` | `#3a9a3a` / `#8d52d0` / `#9a9a9a` | same | dot on the avatar |
| `avatar.1` … `avatar.7` | `#9a5b2a`, `#7a3db8`, `#1f6f8b`, `#4d7a1f`, `#8b3a52`, `#5a5f9e`, `#2f7d6a`, white initial | same | member avatars, by join order, repeating |
| `danger.text` | `state.fork` fg | same | "Leave crew…" |
| `smoke` | `rgba(0,0,0,.3)` | same | behind dialogs |

### 14.2 Surfaces, borders, shadows

| Token | Value |
|---|---|
| `radius.window` | 8 px |
| `radius.card` | 8 px (cards, dialogs, choices, version cards) |
| `radius.row` | 6 px (world rows, member rows, settings rows, bars) |
| `radius.control` | 4 px (buttons, inputs, game-row box) |
| `radius.badge` | 3 px; chips fully rounded |
| `border.width` | 1 px; input bottom border 2 px (`text.tertiary`, focused `accent`) |
| `border.game-row` | 1 px dashed `stroke.strong` |
| `shadow.flyout` | `0 8px 16px rgba(0,0,0,.14)` light, `rgba(0,0,0,.4)` dark |
| `shadow.dialog` | `0 32px 64px rgba(0,0,0,.24)` light, `rgba(0,0,0,.55)` dark (dialogs, notifications, tray menu) |
| `selection.bar` | 3 px `accent` bar at the left of the selected navigation item and world row |
| `focus.ring` | 2 px `text.primary` outline, 1 px offset, 4 px `surface.card` halo |
| `focus.ring.deck` | 3 px `accent` outline, 2 px offset, 7 px `accent.soft` halo, always visible |

### 14.3 Type

| Token | Value |
|---|---|
| `font.ui` | `"Segoe UI Variable", "Segoe UI", system-ui, sans-serif` (not embedded) |
| `font.mono` | `ui-monospace, "Cascadia Mono", Consolas, monospace` (invite link) |
| `type.body` | 1 em (base 14 px; Deck 17 px), line height 1.43, weight 400 |
| `type.body-strong` | 1 em, 600 |
| `type.caption` | 0.857 em, `text.secondary` |
| `type.subtitle` | 1.43 em, 600 (details name, dialog titles, wizard step titles) |
| `type.title` | 2 em, 600 (page titles; 1.6 em when narrow) |
| `type.badge` | 0.786 em, 600 |
| `type.game-row` | heading 0.786 em 700 `text.secondary`; column labels 0.786 em 600 `text.tertiary`; values 0.93 em; letter spacing 0.02 em; game words in the game's capitals |

### 14.4 Icons

Fluent UI System Icons (MIT), regular style, 20 px in navigation and buttons, 16 px in chips and hints; the prototype's drawn icons are placeholders. Meanings: worlds, crew, settings, check, arrow up (sending), arrow down (receiving), clock (waiting), PC (only on this PC), game controller (playing), PC with cross (stopped responding), branch (two versions), share, link, copy, renew, cloud, folder, warning, info, chevron, back, edit, history/restore, open externally, package (mod), close, person with cross (remove), key (make manager), power (start, quit), plus, mail (join another crew), map (find it in the game).

### 14.5 Motion

| Token | Value |
|---|---|
| `motion.spinner` | progress ring, one turn per 1 s, linear |
| `motion.toggle` | switch knob, 150 ms |
| `motion.none` | no other animation; under the system's reduce-motion setting both of the above are off |

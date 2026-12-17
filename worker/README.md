# Crew Worker (Cloudflare)

The storage of one crew: a Cloudflare Worker with one SQLite-backed Durable Object (`Crew`),
deployed by the app into the crew creator's own free Cloudflare account (spec §5.3).
`src/worker.js` is plain JavaScript with no build step; `crates/store-cloudflare` embeds it at
build time (`include_str!`) and uploads it as is, so `cargo build` needs no npm.
After changing the HTTP API, raise `WORKER_VERSION` here and in `crates/store-cloudflare/src/lib.rs`.

## API token for the setup

The creator makes a **user API token** (My Profile → API Tokens) with two permissions:

| Scope | Permission | Access | Used for |
|---|---|---|---|
| Account | Workers Scripts | Edit | workers.dev subdomain (read, create), script upload with its Durable Object and secret, turning on the workers.dev address |
| Account | Account Settings | Read | finding the account (`GET /accounts`) |

Account resources: all accounts (or the one account to use). Zone resources: none needed.

Cloudflare's token page accepts the permissions pre-filled from the link
([template URLs](https://developers.cloudflare.com/fundamentals/api/how-to/account-owned-token-template/)).
The app opens (`TOKEN_PAGE_URL` in `crates/store-cloudflare/src/lib.rs`):

```
https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%2C%7B%22key%22%3A%22account_settings%22%2C%22type%22%3A%22read%22%7D%5D&accountId=%2A&zoneId=all&name=Dirt%20Town%20Sync
```

which is `permissionGroupKeys=[{"key":"workers_scripts","type":"edit"},{"key":"account_settings","type":"read"}]`.
Not yet tried with a real account: if the page opens without the permissions ticked, tick the
two above by hand.

## What the setup does

1. `GET /user/tokens/verify`, `GET /accounts` (the first account is used).
2. `GET /accounts/{id}/workers/subdomain`; when the account has none, `PUT` one named after the
   crew plus a random suffix (`sunday-diggers-x7k2p`).
3. `PUT /accounts/{id}/workers/scripts/dts-crew-<8 random>`: multipart with the module
   `worker.js` (`application/javascript+module`) and metadata: `main_module`,
   `compatibility_date`, bindings `CREW` (Durable Object namespace, class `Crew`) and
   `SETUP_SECRET` (`secret_text`, random, used once), migration
   `{ new_tag: "v1", new_sqlite_classes: ["Crew"] }`.
4. `POST …/scripts/{script}/subdomain` `{ enabled: true }`.
5. Polls `https://<script>.<subdomain>.workers.dev/v1/health` until it answers.
6. `POST /v1/setup` with `X-Setup-Secret`: the creator's device key and the first join code.
   The app writes `crew.json`.

## Updating a running crew Worker

The creator's app keeps the API token in the system credential store (`<crew>:cloudflare-token`).
Once per app start it asks the crew's `/v1/health`; when the version there is older than the
embedded one it:

1. `GET /accounts`, then `GET /accounts/{id}/workers/scripts` per account until one holds the
   crew's script (`dts-crew-…`, the first label of the host). It never uploads into an account
   without it.
2. `PUT /accounts/{id}/workers/scripts/{script}` with the embedded module and metadata
   `main_module`, `compatibility_date` and the `CREW` binding (class `Crew`). No `migrations`:
   the class's migration `v1` is applied already, and the same class and binding keep the Durable
   Object and its data. The one-time `SETUP_SECRET` is not carried over (setup is done).

A failed step leaves the running Worker as it was; the app tries again an hour later. Other
members' apps do nothing. A later change that needs a new Durable Object migration must send
`{ old_tag: "v1", new_tag: "v2", … }` for crews already on `v1`.

Version 3 (uploads and downloads in parts) needs no migration: the class, binding and tag `v1`
stay, the new tables (`staged`, `pieces`) are made by the class's constructor with
`CREATE TABLE IF NOT EXISTS`, and the constructor adds the column `meta.content` once
(`ALTER TABLE`, remembered as `config.schema = 3`), next to the crew's existing files, which stay
where they are and stay readable. Crews on version 1 or 2 are
updated the same way. Until a crew's Worker is updated, a 0.1.9 app sends single requests (up to
20 MB) and shows a larger save as "Too large" with "the crew's storage needs an update".

## HTTP API

Every request except `/v1/health`, `/v1/setup`, `/v1/join` and `/v1/preview` carries
`Authorization: Bearer <device key>`. Errors are `{ "error": "<code>" }`.

| Request | Who | Answer |
|---|---|---|
| `GET /v1/health` | anyone | `{ app: "dirttown-crew", version, max_file, part_size }` (version 3: 200 MB, 4 MB) |
| `POST /v1/setup` `{ device, name, crew_name }` + `X-Setup-Secret` | creator, once | `201 { key, join_code }`; `403` wrong secret; `410` done |
| `POST /v1/preview` `{ join_code }` | anyone with the code | `{ crew_name, members: [name], worlds }`; `403 bad_code`; `410 link_renewed` |
| `POST /v1/join` `{ join_code, device, name }` | anyone with the code | `{ key, crew_name, manager }`; a device already in the crew joins again only with its current key (`Authorization`), which it keeps; otherwise `409 device_taken`; `403`, `410` as above |
| `GET /v1/now` | member | `{ now }` (Worker clock, RFC 3339, seconds) |
| `GET /v1/list?prefix=&after=` | member | `{ files: [{ path, size, written_at, writer }], next }`, 1000 per page |
| `GET /v1/file?path=` | member | bytes; `404`; `413` above 20 MB (read those in parts) |
| `GET /v1/file?path=&part=<n>` | member | the n-th 4 MB part, with `X-Size` (the file's size) and `X-Parts` (its number of parts); `416` past the end. A Worker before version 3 ignores `part` and sends the whole file |
| `PUT /v1/file?path=&mode=new\|own` | member | `201`; `409 exists`; `403` someone else's own path, or `own` on a shared path; `413` above 20 MB (JSON above 64 KB); `422` path outside the layout or `.save` not starting with `DIGSAVEG`; `507 storage_full` |
| `POST /v1/upload` `{ path, mode, size, part_sha256: [hex] }` | member | `201 { id, part_size }`: an upload in parts; `part_sha256` holds the sha256 of each 4 MB part (one per part, lower-case hex); the path and mode rules of `PUT /v1/file`; `409 exists` already at the start (`new`); `413` above 200 MB (JSON above 64 KB); `400` bad size, `400 bad_sha256` wrong number or form of hashes. A device's earlier, unfinished upload of the same path is dropped |
| `PUT /v1/upload/<id>/<n>` + `X-Sha256: <hex>` | that device | `204`; parts in any order, again after a retry (a part already stored is kept, not replaced); each part is 4 MB but the last; `400 bad_sha256` when `X-Sha256` is missing or not the declared hash of part n, or the bytes don't have it (nothing is stored); `400` wrong length; `413` (also a body without Content-Length past the part's length); `416` past the end; `422 not_a_save` (part 0 of a `.save`); `404` unknown, someone else's, committed or expired upload; `507 storage_full` |
| `POST /v1/upload/<id>/commit` | that device | `201`; checks every part is there (`422 incomplete`), then makes the file visible like `PUT /v1/file` in one step by linking the stored parts (no copy, no room needed): of two commits for one path with `new` exactly one wins, the other gets `409 exists` and its upload is dropped |
| `DELETE /v1/upload/<id>` | that device | `204`: the upload and its parts are dropped |
| `DELETE /v1/file?path=` | member | `204` (also when missing); own paths only by their device, otherwise only `worlds/*/v/*` and `worlds/*/blobs/*` |
| `GET /v1/usage` | manager | `{ used_bytes, staged_bytes, database_bytes, worlds: [{ world, bytes }] }`: bytes of every stored file plus unfinished uploads (`staged_bytes`), SQLite's own size, and the 10 worlds that take the most (all files under `worlds/<id>/`, every version), largest first; `403` for members |
| `GET /v1/members` | member | `{ members: [{ device, name, manager, joined_at }] }` |
| `GET /v1/invite` | manager | `{ join_code }`, or `null` for a manager who did not make the current code; `403` for members |
| `POST /v1/invite` | manager | `{ join_code }`: new code; old links answer `410 link_renewed`; keys keep working |
| `POST /v1/members/<device>/manager` | manager | `204`; `404` unknown device |
| `DELETE /v1/members/<device>/manager` | that manager (step down) | `204`; `409 last_manager` |
| `DELETE /v1/members/<device>` | manager, or the device itself (leave) | `204`; its key, member file and claim are deleted; removing another device renews the join code (the remover holds the new one); `409 last_manager` |
| any, with an unknown or removed key | | `401 unknown_key` |

Paths the Worker accepts: `crew.json`, `members/<id>.json`, `batons/<id>.json`,
`worlds/<id>/world.json`, `worlds/<id>/{name,choice,v}/<name>.json`,
`worlds/<id>/blobs/<64 hex>.save` (`<id>`: 1–64 of `A–Z a–z 0–9 _ -`).

Storage: files in 1 MB pieces, their size, Worker time, writer and where the pieces are (`meta`), devices
with the sha256 of their key (`devices`), the sha256 of the join code and of earlier codes
(`config`). The join code itself is not stored; the manager who made the current one keeps a
copy sealed with their own device key (AES-GCM, key derived with HKDF), so only that manager
can read it back. Key, code and setup-secret checks compare hashes in constant time.
Files up to 4 MB, and every file for a Worker before version 3, go in one request; their pieces
are kept under their path (`files`, `meta.content` NULL), as every file of a crew from before
version 3 is. Larger files go in 4 MB parts (spec amendments: saves up to 200 MB), so no request
and no Worker memory holds a whole save: each part is hashed on arrival and stored in `pieces`
(1 MB rows) under the upload's ID only when it has its declared sha256. The commit checks that
every part is there and, in one transaction, writes the `meta` row with `content` = the upload's
ID and drops the `staged` row: the pieces stay where they are and now belong to the file. The
Worker never hashes the whole file; the app that receives a save checks its sha256 (the blob's
name) before placing or restoring it. An upload not continued for an hour (`staged.expires`,
renewed by each part) is dropped by the Durable Object's alarm with its pieces; a committed
upload has no `staged` row any more, so the alarm never touches its pieces. Deleting or
replacing a file frees its pieces, wherever they are. Request bodies are read with a running
count and refused (`413`) past their limit, with or without a Content-Length. A write that
finds no room (`SQLITE_FULL`) answers `507 storage_full`; other plan limits answer `429 quota`.

### Cost of one save (measured)

Measured on Miniflare with a copy of the Worker that sums `cursor.rowsWritten` and reads
`sql.databaseSize` (version 3, linking commit; the review of 2026-12-17 measured the copying
commit that came before it):

| File | Begin | Parts | Commit | Total (+1 alarm) | Later delete | Before (copying commit) |
|------|-------|-------|--------|------------------|--------------|-------------------------|
| 20 MiB | 2 | 45 | 3 | 51 | 21 | 111 |
| 200 MiB | 2 | 450 | 3 | 456 | 201 | 1,056 |

- Storage: the database grows by the file's size once (200 MiB save: 210 MB after the parts,
  the same after the commit, back to the start after the delete). The copying commit needed
  twice the size free.
- Free plan: 100,000 rows written per day per account, so about 219 saves of 200 MiB a day, or
  about 152 with their later pruning, before every other write of the crew.
- The commit of a 200 MiB save took 3 ms locally (before: 4.2 s for hash and copy), so it no
  longer risks the free plan's CPU limit; each part costs one sha256 of 4 MB.

### Storage limit

The app plans with 1 GB per crew (`STORAGE_LIMIT` in `crates/store-cloudflare/src/store.rs`),
the free plan's Durable Object storage per object. Cloudflare's documentation is inconsistent
here: one page gives 1 GB per object on the free plan, another 10 GB. Managers see the use
against this limit on the Crew page (`GET /v1/usage`).

## Develop and test

Install the dev tools once (Windows, from WSL: `cmd.exe /c "npm install"` in this folder).

- `npm test`: Worker tests on Miniflare (`test/worker.test.mjs`): setup, join, keys,
  managers, remove, renew, files, limits, 20 MB round trip, concurrent `write_new`, paging;
  uploads and downloads in parts (25 MB, parts out of order and again, per-part sha256 and
  mismatches, commit checks, magic in the first part, 200 MB limit, concurrent commits, linking
  without a copy, expiry that keeps committed pieces, deletes that free pieces, storage full),
  storage use (its rows read grow with the number of files, not with the stored pieces), bodies without Content-Length, and a version-2 crew's files after the update
  (`test/fixtures/worker-v2.js`, the Worker of app 0.1.8). Two bindings exist for these tests only: `TEST_UPLOAD_TTL_MS` (upload life) and
  `TEST_STORAGE_BYTES` (writes past this size fail as full); the app never sets them.
- `npm run dev`: the Worker on `http://127.0.0.1:8787` with `SETUP_SECRET=dev-setup-secret`.
- Rust adapter against it (spec §5.1 contract tests): start a Worker with fresh state, then run
  the test with its address.

  ```
  npx wrangler dev --port 8787 --var SETUP_SECRET:dev-setup-secret --persist-to .wrangler/contract-1
  DTS_CF_TEST_HOST=127.0.0.1:8787 DTS_CF_TEST_SETUP_SECRET=dev-setup-secret cargo test -p dts-store-cloudflare --test contract
  ```

  From WSL with the Windows cargo, pass the variables through `WSLENV=DTS_CF_TEST_HOST:DTS_CF_TEST_SETUP_SECRET`.
  Without `DTS_CF_TEST_HOST` the test is skipped and `cargo test` passes.

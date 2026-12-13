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

## HTTP API

Every request except `/v1/health`, `/v1/setup`, `/v1/join` and `/v1/preview` carries
`Authorization: Bearer <device key>`. Errors are `{ "error": "<code>" }`.

| Request | Who | Answer |
|---|---|---|
| `GET /v1/health` | anyone | `{ app: "dirttown-crew", version }` |
| `POST /v1/setup` `{ device, name, crew_name }` + `X-Setup-Secret` | creator, once | `201 { key, join_code }`; `403` wrong secret; `410` done |
| `POST /v1/preview` `{ join_code }` | anyone with the code | `{ crew_name, members: [name], worlds }`; `403 bad_code`; `410 link_renewed` |
| `POST /v1/join` `{ join_code, device, name }` | anyone with the code | `{ key, crew_name, manager }`; a device already in the crew joins again only with its current key (`Authorization`), which it keeps; otherwise `409 device_taken`; `403`, `410` as above |
| `GET /v1/now` | member | `{ now }` (Worker clock, RFC 3339, seconds) |
| `GET /v1/list?prefix=&after=` | member | `{ files: [{ path, size, written_at, writer }], next }`, 1000 per page |
| `GET /v1/file?path=` | member | bytes; `404` |
| `PUT /v1/file?path=&mode=new\|own` | member | `201`; `409 exists`; `403` someone else's own path, or `own` on a shared path; `413` above 20 MB (JSON above 64 KB); `422` path outside the layout or `.save` not starting with `DIGSAVEG` |
| `DELETE /v1/file?path=` | member | `204` (also when missing); own paths only by their device, otherwise only `worlds/*/v/*` and `worlds/*/blobs/*` |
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

Storage: files in 1 MB pieces (`files`), their size, Worker time and writer (`meta`), devices
with the sha256 of their key (`devices`), the sha256 of the join code and of earlier codes
(`config`). The join code itself is not stored; the manager who made the current one keeps a
copy sealed with their own device key (AES-GCM, key derived with HKDF), so only that manager
can read it back. Key, code and setup-secret checks compare hashes in constant time.
Uploads and downloads are one request each: 20 MB is well under the Workers request limit
(100 MB on the free plan).

## Develop and test

Install the dev tools once (Windows, from WSL: `cmd.exe /c "npm install"` in this folder).

- `npm test`: Worker tests on Miniflare (`test/worker.test.mjs`): setup, join, keys,
  managers, remove, renew, files, limits, 20 MB round trip, concurrent `write_new`, paging.
- `npm run dev`: the Worker on `http://127.0.0.1:8787` with `SETUP_SECRET=dev-setup-secret`.
- Rust adapter against it (spec §5.1 contract tests): start a Worker with fresh state, then run
  the test with its address.

  ```
  npx wrangler dev --port 8787 --var SETUP_SECRET:dev-setup-secret --persist-to .wrangler/contract-1
  DTS_CF_TEST_HOST=127.0.0.1:8787 DTS_CF_TEST_SETUP_SECRET=dev-setup-secret cargo test -p dts-store-cloudflare --test contract
  ```

  From WSL with the Windows cargo, pass the variables through `WSLENV=DTS_CF_TEST_HOST:DTS_CF_TEST_SETUP_SECRET`.
  Without `DTS_CF_TEST_HOST` the test is skipped and `cargo test` passes.

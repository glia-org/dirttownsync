// Worker version 2 as released with app 0.1.8 (git cfe16ec, worker/src/worker.js), for the upgrade test only.
// Dirt Town Sync crew Worker (spec §5.3, amendments).
//
// One Worker per crew, deployed into the crew creator's Cloudflare account by the app.
// One SQLite-backed Durable Object ("Crew", idFromName("crew")) holds the crew's files in
// pieces, the devices and their key hashes, and the join code's hash.
//
// This file is embedded into the Rust crate `dts-store-cloudflare` at build time and uploaded
// as is: plain JavaScript, no build step, no imports besides `cloudflare:workers`.

import { DurableObject } from "cloudflare:workers";

const WORKER_VERSION = 2; // keep in step with WORKER_VERSION in crates/store-cloudflare

const MAX_FILE = 20 * 1024 * 1024; // 20 MB per file
const MAX_JSON = 64 * 1024; // JSON files at most 64 KB
const PIECE = 1024 * 1024; // SQLite rows are limited to 2 MB; 1 MB pieces leave room
const PAGE = 1000; // list page size
const SAVE_MAGIC = "DIGSAVEG";

const ID = "[A-Za-z0-9_-]{1,64}";
const FILE = "[A-Za-z0-9_-][A-Za-z0-9._-]{0,127}";
const LAYOUT = [
  /^crew\.json$/,
  new RegExp(`^(members|batons)/${ID}\\.json$`),
  new RegExp(`^worlds/${ID}/world\\.json$`),
  new RegExp(`^worlds/${ID}/(name|choice|v)/${FILE}\\.json$`),
  new RegExp(`^worlds/${ID}/blobs/[0-9a-f]{64}\\.save$`),
];
const OWN = /^(members|batons)\/([A-Za-z0-9_-]{1,64})\.json$/;
const PRUNABLE = new RegExp(`^worlds/${ID}/(v|blobs)/`);
const DEVICE = new RegExp(`^${ID}$`);

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/" || url.pathname === "/v1/health") {
      return json(200, { app: "dirttown-crew", version: WORKER_VERSION });
    }
    if (!url.pathname.startsWith("/v1/")) return json(404, { error: "not_found" });
    const stub = env.CREW.get(env.CREW.idFromName("crew"));
    return stub.fetch(request);
  },
};

export class Crew extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS files (path TEXT, piece INT, data BLOB, PRIMARY KEY (path, piece));
      CREATE TABLE IF NOT EXISTS meta (path TEXT PRIMARY KEY, size INT, written_at TEXT, writer TEXT);
      CREATE TABLE IF NOT EXISTS devices (device TEXT PRIMARY KEY, name TEXT, key_hash TEXT,
        manager INT, joined_at TEXT, invite_box TEXT);
      CREATE TABLE IF NOT EXISTS config (key TEXT PRIMARY KEY, value TEXT);
    `);
  }

  async fetch(request) {
    try {
      return await this.route(request);
    } catch (e) {
      if (e instanceof HttpError) return json(e.status, { error: e.code });
      const msg = String(e && e.message ? e.message : e);
      if (/SQLITE_FULL|exceeded|quota/i.test(msg)) return json(507, { error: "quota" });
      return json(500, { error: "internal", detail: msg });
    }
  }

  async route(request) {
    const url = new URL(request.url);
    const p = url.pathname;
    const m = request.method;

    if (p === "/v1/setup" && m === "POST") return this.setup(request);
    if (p === "/v1/join" && m === "POST") return this.join(request);
    if (p === "/v1/preview" && m === "POST") return this.preview(request);

    const me = await this.auth(request);

    if (p === "/v1/now" && m === "GET") return json(200, { now: now() });
    if (p === "/v1/list" && m === "GET") return this.list(url);
    if (p === "/v1/file") {
      const path = url.searchParams.get("path") || "";
      if (m === "GET") return this.read(path);
      if (m === "PUT") return this.write(me, path, url.searchParams.get("mode"), request);
      if (m === "DELETE") return this.remove(me, path);
    }
    if (p === "/v1/members" && m === "GET") return this.members();
    if (p === "/v1/invite" && m === "GET") return this.getInvite(me, request);
    if (p === "/v1/invite" && m === "POST") return this.renewInvite(me, request);

    const mm = p.match(/^\/v1\/members\/([^/]+)(\/manager)?$/);
    if (mm) {
      const device = decodeURIComponent(mm[1]);
      if (mm[2] && m === "POST") return this.makeManager(me, device);
      if (mm[2] && m === "DELETE") return this.stepDown(me, device);
      if (!mm[2] && m === "DELETE") return this.removeMember(me, device);
    }
    return json(404, { error: "not_found" });
  }

  // ------------------------------------------------------------ config helpers

  cfg(key) {
    const rows = this.sql.exec("SELECT value FROM config WHERE key = ?", key).toArray();
    return rows.length ? rows[0].value : null;
  }

  setCfg(key, value) {
    this.sql.exec("INSERT OR REPLACE INTO config (key, value) VALUES (?, ?)", key, value);
  }

  // ------------------------------------------------------------ auth

  async auth(request) {
    const key = bearer(request);
    if (!key) throw new HttpError(401, "unknown_key");
    const hash = await sha256hex(key);
    // Compare against every device without stopping early (constant time per comparison).
    let found = null;
    for (const row of this.sql.exec("SELECT device, name, key_hash, manager FROM devices").toArray()) {
      if (ctEqual(row.key_hash, hash) && !found) found = row;
    }
    if (!found) throw new HttpError(401, "unknown_key");
    return { device: found.device, name: found.name, manager: !!found.manager, key };
  }

  // Checks a join code: "ok", "renewed" (an earlier code) or "bad".
  async checkCode(code) {
    const hash = await sha256hex(normCode(code || ""));
    const current = this.cfg("join_code_hash");
    if (current && ctEqual(current, hash)) return "ok";
    const old = JSON.parse(this.cfg("old_join_hashes") || "[]");
    let renewed = false;
    for (const h of old) if (ctEqual(h, hash)) renewed = true;
    return renewed ? "renewed" : "bad";
  }

  async newJoinCode() {
    const code = crockford(randomBytes(16));
    const prev = this.cfg("join_code_hash");
    if (prev) {
      const old = JSON.parse(this.cfg("old_join_hashes") || "[]");
      old.push(prev);
      this.setCfg("old_join_hashes", JSON.stringify(old.slice(-100)));
    }
    this.setCfg("join_code_hash", await sha256hex(code));
    return code;
  }

  // ------------------------------------------------------------ setup, join, preview

  async setup(request) {
    if (this.cfg("setup_done")) throw new HttpError(410, "setup_done");
    const secret = this.env.SETUP_SECRET;
    if (!secret) throw new HttpError(503, "no_setup_secret");
    const given = request.headers.get("X-Setup-Secret") || "";
    if (!ctEqual(await sha256hex(given), await sha256hex(secret))) throw new HttpError(403, "bad_setup_secret");
    const body = await readJson(request);
    const device = checkDevice(body.device);
    const name = checkName(body.name, 64);
    const crewName = checkName(body.crew_name, 40);
    const key = b64url(randomBytes(32));
    const code = await this.newJoinCode();
    const box = await seal(key, code);
    const hash = await sha256hex(key);
    this.ctx.storage.transactionSync(() => {
      if (this.cfg("setup_done")) throw new HttpError(410, "setup_done");
      this.sql.exec(
        "INSERT OR REPLACE INTO devices (device, name, key_hash, manager, joined_at, invite_box) VALUES (?, ?, ?, 1, ?, ?)",
        device, name, hash, now(), box,
      );
      this.setCfg("crew_name", crewName);
      this.setCfg("setup_done", now());
    });
    return json(201, { key, join_code: code });
  }

  async join(request) {
    const body = await readJson(request);
    const state = await this.checkCode(body.join_code);
    if (state === "renewed") throw new HttpError(410, "link_renewed");
    if (state !== "ok") throw new HttpError(403, "bad_code");
    const device = checkDevice(body.device);
    const name = checkName(body.name, 64);
    const existing = this.sql.exec("SELECT manager, key_hash FROM devices WHERE device = ?", device).toArray();
    if (existing.length) {
      // A device ID is bound to its key: joining again under an existing ID needs that device's
      // current key, and keeps it. Without it the link would let anyone take over a member.
      const given = bearer(request);
      if (!given || !ctEqual(existing[0].key_hash, await sha256hex(given))) throw new HttpError(409, "device_taken");
      this.sql.exec("UPDATE devices SET name = ? WHERE device = ?", name, device);
      return json(200, { key: given, crew_name: this.cfg("crew_name"), manager: !!existing[0].manager });
    }
    const key = b64url(randomBytes(32));
    const hash = await sha256hex(key);
    this.ctx.storage.transactionSync(() => {
      if (this.sql.exec("SELECT 1 FROM devices WHERE device = ?", device).toArray().length) throw new HttpError(409, "device_taken");
      this.sql.exec(
        "INSERT INTO devices (device, name, key_hash, manager, joined_at, invite_box) VALUES (?, ?, ?, 0, ?, NULL)",
        device, name, hash, now(),
      );
    });
    return json(200, { key, crew_name: this.cfg("crew_name"), manager: false });
  }

  async preview(request) {
    const body = await readJson(request);
    const state = await this.checkCode(body.join_code);
    if (state === "renewed") throw new HttpError(410, "link_renewed");
    if (state !== "ok") throw new HttpError(403, "bad_code");
    const members = this.sql.exec("SELECT name FROM devices ORDER BY joined_at").toArray().map((r) => r.name);
    const worlds = this.sql
      .exec("SELECT COUNT(*) AS n FROM meta WHERE path LIKE 'worlds/%/world.json'")
      .one().n;
    return json(200, { crew_name: this.cfg("crew_name"), members, worlds });
  }

  // ------------------------------------------------------------ files

  list(url) {
    const prefix = url.searchParams.get("prefix") || "";
    const after = url.searchParams.get("after") || "";
    const rows = this.sql
      .exec(
        "SELECT path, size, written_at, writer FROM meta WHERE substr(path, 1, ?) = ? AND path > ? ORDER BY path LIMIT ?",
        prefix.length, prefix, after, PAGE + 1,
      )
      .toArray();
    const more = rows.length > PAGE;
    const files = rows.slice(0, PAGE);
    return json(200, { files, next: more ? files[files.length - 1].path : null });
  }

  read(path) {
    const meta = this.sql.exec("SELECT size FROM meta WHERE path = ?", path).toArray();
    if (!meta.length) throw new HttpError(404, "not_found");
    const out = new Uint8Array(meta[0].size);
    let at = 0;
    for (const row of this.sql.exec("SELECT data FROM files WHERE path = ? ORDER BY piece", path)) {
      const piece = new Uint8Array(row.data);
      out.set(piece, at);
      at += piece.length;
    }
    return new Response(out, { status: 200, headers: { "Content-Type": "application/octet-stream" } });
  }

  async write(me, path, mode, request) {
    if (mode !== "new" && mode !== "own") throw new HttpError(400, "bad_mode");
    if (!LAYOUT.some((re) => re.test(path))) throw new HttpError(422, "bad_path");
    const own = path.match(OWN);
    if (mode === "own" && (!own || own[2] !== me.device)) throw new HttpError(403, "not_own_path");
    if (mode === "new" && own && own[2] !== me.device) throw new HttpError(403, "not_own_path");
    const limit = path.endsWith(".json") ? MAX_JSON : MAX_FILE;
    const declared = Number(request.headers.get("Content-Length") || "0");
    if (declared > limit) {
      // read and drop the body, so the client gets the answer instead of a reset connection
      if (request.body) for await (const _ of request.body);
      throw new HttpError(413, "too_large");
    }
    const data = new Uint8Array(await request.arrayBuffer());
    if (data.length > limit) throw new HttpError(413, "too_large");
    if (path.endsWith(".save")) {
      const head = new TextDecoder().decode(data.subarray(0, SAVE_MAGIC.length));
      if (head !== SAVE_MAGIC) throw new HttpError(422, "not_a_save");
    }
    // No await from here on: the existence check and the write are one step,
    // so of two concurrent write_new calls exactly one wins.
    this.ctx.storage.transactionSync(() => {
      const exists = this.sql.exec("SELECT 1 FROM meta WHERE path = ?", path).toArray().length > 0;
      if (exists && mode === "new") throw new HttpError(409, "exists");
      this.sql.exec("DELETE FROM files WHERE path = ?", path);
      const pieces = Math.max(1, Math.ceil(data.length / PIECE));
      for (let n = 0; n < pieces; n++) {
        const piece = data.slice(n * PIECE, (n + 1) * PIECE).buffer;
        this.sql.exec("INSERT INTO files (path, piece, data) VALUES (?, ?, ?)", path, n, piece);
      }
      this.sql.exec(
        "INSERT OR REPLACE INTO meta (path, size, written_at, writer) VALUES (?, ?, ?, ?)",
        path, data.length, now(), me.device,
      );
    });
    return new Response(null, { status: 201 });
  }

  remove(me, path) {
    const own = path.match(OWN);
    if (own) {
      if (own[2] !== me.device) throw new HttpError(403, "not_own_path");
    } else if (!PRUNABLE.test(path)) {
      throw new HttpError(403, "not_deletable");
    }
    this.deleteFile(path);
    return new Response(null, { status: 204 });
  }

  deleteFile(path) {
    this.ctx.storage.transactionSync(() => {
      this.sql.exec("DELETE FROM files WHERE path = ?", path);
      this.sql.exec("DELETE FROM meta WHERE path = ?", path);
    });
  }

  // ------------------------------------------------------------ members and managers

  members() {
    const members = this.sql
      .exec("SELECT device, name, manager, joined_at FROM devices ORDER BY joined_at")
      .toArray()
      .map((r) => ({ device: r.device, name: r.name, manager: !!r.manager, joined_at: r.joined_at }));
    return json(200, { members });
  }

  managerCount() {
    return this.sql.exec("SELECT COUNT(*) AS n FROM devices WHERE manager = 1").one().n;
  }

  makeManager(me, device) {
    if (!me.manager) throw new HttpError(403, "not_manager");
    const r = this.sql.exec("UPDATE devices SET manager = 1 WHERE device = ?", device);
    if (r.rowsWritten === 0) throw new HttpError(404, "not_found");
    return new Response(null, { status: 204 });
  }

  stepDown(me, device) {
    if (device !== me.device) throw new HttpError(403, "not_self");
    if (!me.manager) return new Response(null, { status: 204 });
    if (this.managerCount() <= 1) throw new HttpError(409, "last_manager");
    this.sql.exec("UPDATE devices SET manager = 0, invite_box = NULL WHERE device = ?", device);
    return new Response(null, { status: 204 });
  }

  async removeMember(me, device) {
    if (!me.manager && device !== me.device) throw new HttpError(403, "not_manager");
    const rows = this.sql.exec("SELECT manager FROM devices WHERE device = ?", device).toArray();
    if (!rows.length) return new Response(null, { status: 204 });
    if (rows[0].manager && this.managerCount() <= 1) throw new HttpError(409, "last_manager");
    this.ctx.storage.transactionSync(() => {
      this.sql.exec("DELETE FROM devices WHERE device = ?", device);
      for (const path of [`members/${device}.json`, `batons/${device}.json`]) {
        this.sql.exec("DELETE FROM files WHERE path = ?", path);
        this.sql.exec("DELETE FROM meta WHERE path = ?", path);
      }
    });
    // A removed member must not come straight back with the link they had: the manager who
    // removed them gets a new one (as with POST /v1/invite). Leaving keeps the link.
    if (device !== me.device) await this.issueInvite(me);
    return new Response(null, { status: 204 });
  }

  // ------------------------------------------------------------ invite

  // The join code itself is never stored. The manager who made the current code keeps a copy
  // sealed with their own device key (stored only as a hash), so only that manager can open it.
  async getInvite(me) {
    if (!me.manager) throw new HttpError(403, "not_manager");
    const row = this.sql.exec("SELECT invite_box FROM devices WHERE device = ?", me.device).one();
    let code = null;
    if (row.invite_box) {
      try {
        const c = await open(me.key, row.invite_box);
        if (ctEqual(await sha256hex(c), this.cfg("join_code_hash") || "")) code = c;
      } catch (_) {
        code = null;
      }
    }
    return json(200, { join_code: code });
  }

  async renewInvite(me) {
    if (!me.manager) throw new HttpError(403, "not_manager");
    return json(200, { join_code: await this.issueInvite(me) });
  }

  // A new join code; only `me` can read it back.
  async issueInvite(me) {
    const code = await this.newJoinCode();
    const box = await seal(me.key, code);
    this.sql.exec("UPDATE devices SET invite_box = NULL");
    this.sql.exec("UPDATE devices SET invite_box = ? WHERE device = ?", box, me.device);
    return code;
  }
}

// ---------------------------------------------------------------- helpers

class HttpError extends Error {
  constructor(status, code) {
    super(code);
    this.status = status;
    this.code = code;
  }
}

function json(status, value) {
  return new Response(JSON.stringify(value), { status, headers: { "Content-Type": "application/json" } });
}

async function readJson(request) {
  const text = await request.text();
  if (text.length > MAX_JSON) throw new HttpError(413, "too_large");
  try {
    const v = JSON.parse(text);
    if (v && typeof v === "object") return v;
  } catch (_) {}
  throw new HttpError(400, "bad_json");
}

function bearer(request) {
  const h = request.headers.get("Authorization") || "";
  return h.startsWith("Bearer ") ? h.slice(7).trim() : "";
}

function checkDevice(d) {
  if (typeof d !== "string" || !DEVICE.test(d)) throw new HttpError(400, "bad_device");
  return d;
}

function checkName(n, max) {
  if (typeof n !== "string") throw new HttpError(400, "bad_name");
  const t = n.trim();
  if (t.length < 1 || t.length > max) throw new HttpError(400, "bad_name");
  return t;
}

function now() {
  return new Date().toISOString().replace(/\.\d+Z$/, "Z");
}

function randomBytes(n) {
  const b = new Uint8Array(n);
  crypto.getRandomValues(b);
  return b;
}

function b64url(bytes) {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function unb64url(s) {
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/"));
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

function crockford(bytes) {
  let bits = 0;
  let value = 0;
  let out = "";
  for (const b of bytes) {
    value = (value << 8) | b;
    bits += 8;
    while (bits >= 5) {
      out += CROCKFORD[(value >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }
  if (bits > 0) out += CROCKFORD[(value << (5 - bits)) & 31];
  return out;
}

// Join codes are read the way people type them: case, dashes and spaces ignored, I/L → 1, O → 0.
function normCode(s) {
  return String(s).toUpperCase().replace(/[\s-]/g, "").replace(/[IL]/g, "1").replace(/O/g, "0");
}

async function sha256hex(s) {
  const d = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s));
  return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function ctEqual(a, b) {
  if (typeof a !== "string" || typeof b !== "string" || a.length !== b.length) return false;
  let r = 0;
  for (let i = 0; i < a.length; i++) r |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return r === 0;
}

async function boxKey(deviceKey) {
  const ikm = await crypto.subtle.importKey("raw", new TextEncoder().encode(deviceKey), "HKDF", false, ["deriveKey"]);
  return crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: new TextEncoder().encode("dts invite v1") },
    ikm,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}

async function seal(deviceKey, text) {
  const iv = randomBytes(12);
  const ct = new Uint8Array(
    await crypto.subtle.encrypt({ name: "AES-GCM", iv }, await boxKey(deviceKey), new TextEncoder().encode(text)),
  );
  const out = new Uint8Array(iv.length + ct.length);
  out.set(iv);
  out.set(ct, iv.length);
  return b64url(out);
}

async function open(deviceKey, box) {
  const raw = unb64url(box);
  const pt = await crypto.subtle.decrypt({ name: "AES-GCM", iv: raw.subarray(0, 12) }, await boxKey(deviceKey), raw.subarray(12));
  return new TextDecoder().decode(pt);
}

// Worker tests on Miniflare (local workerd with SQLite Durable Objects): `npm test`.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { Miniflare, convertV4MiniflareOptions } from "miniflare";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";

const SECRET = "test-setup-secret";
const BASE = "http://crew.test";
const A = "AAAAAAAAAAAAAAAAAAAAAAAAAA"; // creator
const B = "BBBBBBBBBBBBBBBBBBBBBBBBBB";
const C = "CCCCCCCCCCCCCCCCCCCCCCCCCC";
const SHA = "a".repeat(64);

let mf;
let keyA, keyB, keyC, code;

// `script`: the Worker's code, relative to this folder (the current one by default).
function options(extra = {}, script = "../src/worker.js") {
  return convertV4MiniflareOptions({
    modules: true,
    scriptPath: fileURLToPath(new URL(script, import.meta.url)),
    compatibilityDate: "2025-06-01",
    durableObjects: { CREW: { className: "Crew", useSQLite: true } },
    bindings: { SETUP_SECRET: SECRET, ...extra },
  });
}

function fresh(extra = {}, script) {
  return new Miniflare(options(extra, script));
}

async function call(method, path, { key, body, headers = {}, raw, on } = {}) {
  const h = { ...headers };
  if (key) h.Authorization = `Bearer ${key}`;
  let b;
  if (raw !== undefined) b = raw;
  else if (body !== undefined) {
    b = JSON.stringify(body);
    h["Content-Type"] = "application/json";
  }
  const res = await (on || mf).dispatchFetch(BASE + path, { method, headers: h, body: b });
  const buf = new Uint8Array(await res.arrayBuffer());
  let json = null;
  try {
    json = JSON.parse(new TextDecoder().decode(buf));
  } catch (_) {}
  return { status: res.status, json, bytes: buf, headers: res.headers };
}

const put = (key, path, data, mode = "new", on) =>
  call("PUT", `/v1/file?path=${encodeURIComponent(path)}&mode=${mode}`, { key, raw: data, on });
const get = (key, path) => call("GET", `/v1/file?path=${encodeURIComponent(path)}`, { key });
const del = (key, path) => call("DELETE", `/v1/file?path=${encodeURIComponent(path)}`, { key });
const enc = (s) => new TextEncoder().encode(s);
function save(size) {
  const b = new Uint8Array(size);
  b.set(enc("DIGSAVEG"));
  for (let i = 8; i < size; i++) b[i] = (i * 31) & 255;
  return b;
}

before(async () => {
  mf = fresh();
  await mf.ready;
});
after(async () => {
  await mf.dispose();
});

test("health answers without a key", async () => {
  const r = await call("GET", "/v1/health");
  assert.equal(r.status, 200);
  assert.equal(r.json.app, "dirttown-crew");
});

test("setup needs the secret and works once", async () => {
  let r = await call("POST", "/v1/setup", { headers: { "X-Setup-Secret": "wrong" }, body: { device: A, name: "Anna", crew_name: "Diggers" } });
  assert.equal(r.status, 403);
  r = await call("POST", "/v1/setup", { headers: { "X-Setup-Secret": SECRET }, body: { device: A, name: "Anna", crew_name: "Diggers" } });
  assert.equal(r.status, 201);
  keyA = r.json.key;
  code = r.json.join_code;
  assert.match(code, /^[0-9A-HJKMNP-TV-Z]{26}$/);
  r = await call("POST", "/v1/setup", { headers: { "X-Setup-Secret": SECRET }, body: { device: B, name: "X", crew_name: "Y" } });
  assert.equal(r.status, 410);
});

test("requests without a valid key are refused", async () => {
  assert.equal((await call("GET", "/v1/now")).status, 401);
  const r = await call("GET", "/v1/now", { key: "nonsense" });
  assert.equal(r.status, 401);
  assert.equal(r.json.error, "unknown_key");
});

test("now is RFC 3339 with seconds", async () => {
  const r = await call("GET", "/v1/now", { key: keyA });
  assert.match(r.json.now, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/);
});

test("preview and join with the code; wrong code refused", async () => {
  let r = await call("POST", "/v1/preview", { body: { join_code: code } });
  assert.equal(r.status, 200);
  assert.deepEqual(r.json, { crew_name: "Diggers", members: ["Anna"], worlds: 0 });
  r = await call("POST", "/v1/join", { body: { join_code: "0".repeat(26), device: B, name: "Ben" } });
  assert.equal(r.status, 403);
  assert.equal(r.json.error, "bad_code");
  // typed in lower case with dashes still works
  const typed = code.toLowerCase().replace(/(.{4})/g, "$1-");
  r = await call("POST", "/v1/join", { body: { join_code: typed, device: B, name: "Ben" } });
  assert.equal(r.status, 200);
  assert.equal(r.json.manager, false);
  assert.equal(r.json.crew_name, "Diggers");
  keyB = r.json.key;
  r = await call("POST", "/v1/join", { body: { join_code: code, device: C, name: "Chris" } });
  keyC = r.json.key;
  assert.equal((await call("GET", "/v1/now", { key: keyB })).status, 200);
});

test("joining again with the device's own key keeps that key", async () => {
  const r = await call("POST", "/v1/join", { key: keyC, body: { join_code: code, device: C, name: "Chris" } });
  assert.equal(r.status, 200);
  assert.equal(r.json.key, keyC);
  assert.equal(r.json.manager, false);
  assert.equal((await call("GET", "/v1/now", { key: keyC })).status, 200);
});

test("the link does not let anyone take over another member's device ID", async () => {
  // without a key, or with another member's key: refused, and the owner keeps key and role
  for (const key of [undefined, keyB]) {
    const r = await call("POST", "/v1/join", { key, body: { join_code: code, device: A, name: "Mallory" } });
    assert.equal(r.status, 409);
    assert.equal(r.json.error, "device_taken");
    assert.equal(r.json.key, undefined);
  }
  assert.equal((await call("POST", "/v1/join", { body: { join_code: code, device: C, name: "Mallory" } })).status, 409);
  assert.equal((await call("GET", "/v1/now", { key: keyA })).status, 200);
  assert.equal((await call("GET", "/v1/now", { key: keyC })).status, 200);
  const m = (await call("GET", "/v1/members", { key: keyA })).json.members;
  assert.deepEqual(m.map((x) => [x.device, x.name, x.manager]).slice(0, 1), [[A, "Anna", true]]);
  assert.equal(m.find((x) => x.device === C).name, "Chris");
});

test("members list", async () => {
  const r = await call("GET", "/v1/members", { key: keyB });
  assert.deepEqual(r.json.members.map((m) => [m.device, m.name, m.manager]), [
    [A, "Anna", true],
    [B, "Ben", false],
    [C, "Chris", false],
  ]);
});

test("invite link only for managers", async () => {
  let r = await call("GET", "/v1/invite", { key: keyA });
  assert.equal(r.status, 200);
  assert.equal(r.json.join_code, code);
  r = await call("GET", "/v1/invite", { key: keyB });
  assert.equal(r.status, 403);
  r = await call("POST", "/v1/invite", { key: keyB });
  assert.equal(r.status, 403);
});

test("write_new, read, list, write_own, delete", async () => {
  assert.equal((await put(keyA, "crew.json", enc('{"layout":1}'))).status, 201);
  let r = await put(keyB, "crew.json", enc("{}"));
  assert.equal(r.status, 409);
  r = await get(keyB, "crew.json");
  assert.equal(r.status, 200);
  assert.equal(new TextDecoder().decode(r.bytes), '{"layout":1}');
  assert.equal((await get(keyB, "worlds/W1/world.json")).status, 404);

  assert.equal((await put(keyB, `members/${B}.json`, enc('{"v":1}'), "own")).status, 201);
  assert.equal((await put(keyB, `members/${B}.json`, enc('{"v":2}'), "own")).status, 201);
  assert.equal(new TextDecoder().decode((await get(keyA, `members/${B}.json`)).bytes), '{"v":2}');
  // own path of another device, or own mode on a shared path
  assert.equal((await put(keyB, `members/${A}.json`, enc("{}"), "own")).status, 403);
  assert.equal((await put(keyB, `batons/${A}.json`, enc("{}"), "new")).status, 403);
  assert.equal((await put(keyB, "worlds/W1/world.json", enc("{}"), "own")).status, 403);

  await put(keyA, "worlds/W1/world.json", enc("{}"));
  await put(keyA, "worlds/W1/v/0000000100-A-aaaaaaaa.json", enc("{}"));
  await put(keyA, `worlds/W1/blobs/${SHA}.save`, save(100));
  await put(keyA, "worlds/W10/world.json", enc("{}"));
  r = await call("GET", "/v1/list?prefix=worlds/W1/", { key: keyB });
  assert.deepEqual(r.json.files.map((f) => f.path), [
    "worlds/W1/blobs/" + SHA + ".save",
    "worlds/W1/v/0000000100-A-aaaaaaaa.json",
    "worlds/W1/world.json",
  ]);
  const blob = r.json.files[0];
  assert.equal(blob.size, 100);
  assert.equal(blob.writer, A);
  assert.match(blob.written_at, /Z$/);
  assert.equal(r.json.next, null);

  // delete: own paths by their device, versions and blobs by anyone, nothing else
  assert.equal((await del(keyA, `members/${B}.json`)).status, 403);
  assert.equal((await del(keyB, "crew.json")).status, 403);
  assert.equal((await del(keyB, "worlds/W1/world.json")).status, 403);
  assert.equal((await del(keyB, "worlds/W1/v/0000000100-A-aaaaaaaa.json")).status, 204);
  assert.equal((await del(keyB, "worlds/W1/v/0000000100-A-aaaaaaaa.json")).status, 204);
  assert.equal((await del(keyB, `members/${B}.json`)).status, 204);
  assert.equal((await get(keyB, `members/${B}.json`)).status, 404);

  r = await call("POST", "/v1/preview", { body: { join_code: code } });
  assert.equal(r.json.worlds, 2);
});

test("limits: layout, .save magic, JSON size, 20 MB", async () => {
  assert.equal((await put(keyA, "elsewhere/x.json", enc("{}"))).status, 422);
  assert.equal((await put(keyA, "worlds/W1/../crew.json", enc("{}"))).status, 422);
  assert.equal((await put(keyA, "worlds/W1/blobs/ABC.save", save(10))).status, 422);
  assert.equal((await put(keyA, "worlds/W1/blobs/" + "b".repeat(64) + ".save", enc("NOTASAVE-----"))).status, 422);
  assert.equal((await put(keyA, "worlds/W1/name/x.json", new Uint8Array(64 * 1024 + 1))).status, 413);
  assert.equal((await put(keyA, "worlds/W1/name/y.json", new Uint8Array(64 * 1024))).status, 201);
  assert.equal((await put(keyA, "worlds/W1/blobs/" + "c".repeat(64) + ".save", save(20 * 1024 * 1024 + 1))).status, 413);
});

test("20 MB file round-trips in pieces", async () => {
  const data = save(20 * 1024 * 1024);
  const path = "worlds/W2/blobs/" + "d".repeat(64) + ".save";
  assert.equal((await put(keyB, path, data)).status, 201);
  const r = await get(keyC, path);
  assert.equal(r.status, 200);
  assert.equal(r.bytes.length, data.length);
  assert.ok(Buffer.from(r.bytes).equals(Buffer.from(data)));
});

test("concurrent write_new: exactly one wins", async () => {
  for (let round = 0; round < 5; round++) {
    const path = `worlds/W3/v/000000000${round}-X-race.json`;
    const results = await Promise.all([
      put(keyA, path, enc('{"by":"A"}')),
      put(keyB, path, enc('{"by":"B"}')),
      put(keyC, path, enc('{"by":"C"}')),
    ]);
    const statuses = results.map((r) => r.status).sort();
    assert.deepEqual(statuses, [201, 409, 409]);
    const winner = ["A", "B", "C"][results.findIndex((r) => r.status === 201)];
    const body = JSON.parse(new TextDecoder().decode((await get(keyA, path)).bytes));
    assert.equal(body.by, winner);
  }
});

test("list pages after 1000 entries", async () => {
  for (let i = 0; i < 1005; i++) {
    const r = await put(keyA, `worlds/W4/choice/${String(i).padStart(5, "0")}.json`, enc("{}"));
    assert.equal(r.status, 201);
  }
  let r = await call("GET", "/v1/list?prefix=worlds/W4/", { key: keyA });
  assert.equal(r.json.files.length, 1000);
  assert.equal(r.json.next, "worlds/W4/choice/00999.json");
  r = await call("GET", `/v1/list?prefix=worlds/W4/&after=${encodeURIComponent(r.json.next)}`, { key: keyA });
  assert.equal(r.json.files.length, 5);
  assert.equal(r.json.next, null);
});

test("managers: make, step down, last manager stays", async () => {
  assert.equal((await call("POST", `/v1/members/${C}/manager`, { key: keyB })).status, 403);
  assert.equal((await call("DELETE", `/v1/members/${A}/manager`, { key: keyA })).status, 409);
  assert.equal((await call("DELETE", `/v1/members/${A}`, { key: keyA })).status, 409);
  assert.equal((await call("POST", `/v1/members/${B}/manager`, { key: keyA })).status, 204);
  assert.equal((await call("POST", `/v1/members/NOBODY/manager`, { key: keyA })).status, 404);
  // a manager cannot take another's role away by step-down
  assert.equal((await call("DELETE", `/v1/members/${A}/manager`, { key: keyB })).status, 403);
  assert.equal((await call("DELETE", `/v1/members/${A}/manager`, { key: keyA })).status, 204);
  let m = (await call("GET", "/v1/members", { key: keyA })).json.members;
  assert.deepEqual(m.filter((x) => x.manager).map((x) => x.device), [B]);
  assert.equal((await call("DELETE", `/v1/members/${B}/manager`, { key: keyB })).status, 409);
  assert.equal((await call("POST", `/v1/members/${A}/manager`, { key: keyB })).status, 204);
});

test("renew: old link gets link_renewed, keys keep working, only the renewer sees the link", async () => {
  const r = await call("POST", "/v1/invite", { key: keyB });
  assert.equal(r.status, 200);
  const newCode = r.json.join_code;
  assert.notEqual(newCode, code);
  let j = await call("POST", "/v1/join", { body: { join_code: code, device: "DDDDDDDDDDDDDDDDDDDDDDDDDD", name: "Dora" } });
  assert.equal(j.status, 410);
  assert.equal(j.json.error, "link_renewed");
  assert.equal((await call("POST", "/v1/preview", { body: { join_code: code } })).status, 410);
  for (const k of [keyA, keyB, keyC]) assert.equal((await call("GET", "/v1/now", { key: k })).status, 200);
  assert.equal((await call("GET", "/v1/invite", { key: keyB })).json.join_code, newCode);
  assert.equal((await call("GET", "/v1/invite", { key: keyA })).json.join_code, null);
  code = newCode;
});

test("remove: the member's key stops, files go; members may leave", async () => {
  await put(keyC, `batons/${C}.json`, enc("{}"), "own");
  assert.equal((await call("DELETE", `/v1/members/${C}`, { key: keyC.slice(0, 5) })).status, 401);
  // not a manager: cannot remove others
  const D = "DDDDDDDDDDDDDDDDDDDDDDDDDD";
  const keyD = (await call("POST", "/v1/join", { body: { join_code: code, device: D, name: "Dora" } })).json.key;
  assert.equal((await call("DELETE", `/v1/members/${C}`, { key: keyD })).status, 403);
  assert.equal((await call("DELETE", `/v1/members/${C}`, { key: keyA })).status, 204);
  const r = await call("GET", "/v1/list?prefix=", { key: keyC });
  assert.equal(r.status, 401);
  assert.equal((await get(keyA, `batons/${C}.json`)).status, 404);
  // leave
  assert.equal((await call("DELETE", `/v1/members/${D}`, { key: keyD })).status, 204);
  assert.equal((await call("GET", "/v1/now", { key: keyD })).status, 401);
  const m = (await call("GET", "/v1/members", { key: keyA })).json.members.map((x) => x.device);
  assert.deepEqual(m, [A, B]);
});

test("a removed member can't come back with the link they had", async () => {
  // A removed C in the test before, so A holds the current link; removing C again changes it
  code = (await call("GET", "/v1/invite", { key: keyA })).json.join_code;
  assert.ok(code);
  const keyC2 = (await call("POST", "/v1/join", { body: { join_code: code, device: C, name: "Chris" } })).json.key;
  assert.ok(keyC2);
  assert.equal((await call("DELETE", `/v1/members/${C}`, { key: keyA })).status, 204);
  const j = await call("POST", "/v1/join", { key: keyC2, body: { join_code: code, device: C, name: "Chris" } });
  assert.equal(j.status, 410);
  assert.equal(j.json.error, "link_renewed");
  const fresh = (await call("GET", "/v1/invite", { key: keyA })).json.join_code;
  assert.ok(fresh && fresh !== code);
  assert.equal((await call("GET", "/v1/invite", { key: keyB })).json.join_code, null);
  for (const k of [keyA, keyB]) assert.equal((await call("GET", "/v1/now", { key: k })).status, 200);
  // with a new invite from a manager they can join again
  assert.equal((await call("POST", "/v1/join", { body: { join_code: fresh, device: C, name: "Chris" } })).status, 200);
  // leaving on one's own keeps the link
  const keyC3 = (await call("POST", "/v1/join", { key: undefined, body: { join_code: fresh, device: "EEEEEEEEEEEEEEEEEEEEEEEEEE", name: "Eve" } })).json.key;
  assert.equal((await call("DELETE", "/v1/members/EEEEEEEEEEEEEEEEEEEEEEEEEE", { key: keyC3 })).status, 204);
  assert.equal((await call("GET", "/v1/invite", { key: keyA })).json.join_code, fresh);
});

test("health reports the Worker version and its limits", async () => {
  const r = await call("GET", "/v1/health");
  assert.equal(r.json.version, 3);
  assert.equal(r.json.max_file, 200 * MB);
  assert.equal(r.json.part_size, PART);
});

// ---------------------------------------------------------------- uploads and downloads in parts (v3)

const MB = 1024 * 1024;
const PART = 4 * MB;
const sha256 = async (bytes) => Buffer.from(await crypto.subtle.digest("SHA-256", bytes)).toString("hex");
const blobPath = (c) => `worlds/W5/blobs/${c.repeat(64)}.save`;
const partsOf = (data) => {
  const out = [];
  for (let at = 0; at < data.length; at += PART) out.push(data.subarray(at, at + PART));
  return out;
};
const begin = async (key, path, data, extra = {}, on) => {
  const part_sha256 = await Promise.all(partsOf(data).map(sha256));
  return call("POST", "/v1/upload", { key, on, body: { path, mode: "new", size: data.length, part_sha256, ...extra } });
};
// Sends the part's sha256 along (or `sha`, when given).
const part = async (key, id, n, bytes, on, sha) =>
  call("PUT", `/v1/upload/${id}/${n}`, { key, raw: bytes, on, headers: { "X-Sha256": sha ?? (await sha256(bytes)) } });
const commit = (key, id, on) => call("POST", `/v1/upload/${id}/commit`, { key, on });
async function upload(key, path, data, on) {
  const b = await begin(key, path, data, {}, on);
  assert.equal(b.status, 201, JSON.stringify(b.json));
  const ps = partsOf(data);
  for (let n = 0; n < ps.length; n++) assert.equal((await part(key, b.json.id, n, ps[n], on)).status, 204);
  return commit(key, b.json.id, on);
}
async function download(key, path, on) {
  const first = await call("GET", `/v1/file?path=${encodeURIComponent(path)}&part=0`, { key, on });
  if (first.status !== 200) return first;
  const n = Number(first.headers.get("X-Parts"));
  const chunks = [first.bytes];
  for (let i = 1; i < n; i++) chunks.push((await call("GET", `/v1/file?path=${encodeURIComponent(path)}&part=${i}`, { key, on })).bytes);
  return { status: 200, size: Number(first.headers.get("X-Size")), parts: n, bytes: Buffer.concat(chunks) };
}

test("a 25 MB save goes up and down in parts, parts in any order and sent again", async () => {
  const data = save(25 * MB + 123);
  const path = blobPath("e");
  const b = await begin(keyA, path, data);
  assert.equal(b.status, 201);
  assert.equal(b.json.part_size, PART);
  const ps = partsOf(data);
  assert.equal(ps.length, 7);
  // last part first, one part twice (a retry), the first part last
  for (const n of [6, 3, 1, 2, 3, 4, 5, 0]) assert.equal((await part(keyA, b.json.id, n, ps[n])).status, 204);
  // not visible before the commit
  assert.equal((await get(keyB, path)).status, 404);
  assert.equal((await commit(keyA, b.json.id)).status, 201);
  // the upload is gone after its commit
  assert.equal((await commit(keyA, b.json.id)).status, 404);
  const r = await download(keyB, path);
  assert.equal(r.parts, 7);
  assert.equal(r.size, data.length);
  assert.ok(r.bytes.equals(Buffer.from(data)));
  const l = await call("GET", `/v1/list?prefix=${encodeURIComponent(path)}`, { key: keyB });
  assert.equal(l.json.files[0].size, data.length);
  assert.equal(l.json.files[0].writer, A);
  // a version-2 client's single GET: refused above 20 MB (the whole file in one answer)
  const single = await get(keyB, path);
  assert.equal(single.status, 413);
  assert.equal(single.json.error, "too_large");
  // parts past the end
  assert.equal((await call("GET", `/v1/file?path=${encodeURIComponent(path)}&part=7`, { key: keyB })).status, 416);
  // and write_new semantics: the path exists now
  assert.equal((await begin(keyB, path, data)).status, 409);
});

test("files up to 20 MB still work with single requests (version-2 clients), and in parts too", async () => {
  const data = save(9 * MB);
  const path = blobPath("f");
  assert.equal((await put(keyB, path, data)).status, 201);
  const whole = await get(keyA, path);
  assert.equal(whole.headers.get("X-Parts"), null);
  assert.ok(Buffer.from(whole.bytes).equals(Buffer.from(data)));
  const parts = await download(keyA, path);
  assert.equal(parts.parts, 3);
  assert.ok(parts.bytes.equals(Buffer.from(data)));
  // a file written in parts reads with one request when small enough
  const small = save(5 * MB);
  assert.equal((await upload(keyA, blobPath("0"), small)).status, 201);
  assert.ok(Buffer.from((await get(keyB, blobPath("0"))).bytes).equals(Buffer.from(small)));
  // a single PUT stays limited to 20 MB (exactly 20 MB works: earlier test)
  assert.equal((await put(keyA, blobPath("1"), save(20 * MB + 1))).status, 413);
});

test("begin checks path, own paths, mode, size limits and the parts' sha256s", async () => {
  const data = save(5 * MB);
  assert.equal((await begin(keyA, "elsewhere/x.save", data)).status, 422);
  assert.equal((await begin(keyB, `members/${A}.json`, enc("{}"), { mode: "own" })).status, 403);
  assert.equal((await begin(keyB, "worlds/W5/world.json", enc("{}"), { mode: "own" })).status, 403);
  assert.equal((await begin(keyA, blobPath("2"), data, { mode: "replace" })).status, 400);
  // one sha256 per 4 MB part, 64 lower-case hex digits each
  assert.equal((await begin(keyA, blobPath("2"), data, { part_sha256: [SHA] })).json.error, "bad_sha256", "too few");
  assert.equal((await begin(keyA, blobPath("2"), data, { part_sha256: [SHA, SHA, SHA] })).status, 400, "too many");
  assert.equal((await begin(keyA, blobPath("2"), data, { part_sha256: [SHA, "ABC"] })).status, 400);
  assert.equal((await begin(keyA, blobPath("2"), data, { part_sha256: undefined })).status, 400);
  assert.equal((await begin(keyA, blobPath("2"), data, { size: 0 })).status, 400);
  // 200 MB is the limit (declared size; no data needed)
  let r = await begin(keyA, blobPath("2"), data, { size: 200 * MB + 1 });
  assert.equal(r.status, 413);
  assert.equal(r.json.error, "too_large");
  r = await begin(keyA, blobPath("2"), data, { size: 200 * MB, part_sha256: Array(50).fill(SHA) });
  assert.equal(r.status, 201);
  assert.equal((await call("DELETE", `/v1/upload/${r.json.id}`, { key: keyA })).status, 204);
  assert.equal((await part(keyA, r.json.id, 0, data.subarray(0, PART))).status, 404, "aborted");
  // JSON files stay at 64 KB
  assert.equal((await begin(keyA, "worlds/W5/name/x.json", enc("{}"), { size: 64 * 1024 + 1 })).status, 413);
  // no key, no upload
  assert.equal((await call("POST", "/v1/upload", { body: { path: blobPath("2"), size: 1, part_sha256: [SHA] } })).status, 401);
});

test("parts: the first part of a save must start with DIGSAVEG, sizes must fit, uploads are per device", async () => {
  const bad = save(9 * MB);
  bad.set(enc("NOTASAVE"));
  let b = await begin(keyA, blobPath("3"), bad);
  // the later parts are taken, the first is refused
  assert.equal((await part(keyA, b.json.id, 2, partsOf(bad)[2])).status, 204);
  let r = await part(keyA, b.json.id, 0, partsOf(bad)[0]);
  assert.equal(r.status, 422);
  assert.equal(r.json.error, "not_a_save");
  assert.equal((await commit(keyA, b.json.id)).json.error, "incomplete");

  const data = save(9 * MB);
  b = await begin(keyA, blobPath("4"), data);
  const id = b.json.id;
  const ps = partsOf(data);
  assert.equal((await part(keyA, id, 0, ps[0].subarray(1))).status, 400, "short part");
  assert.equal((await part(keyA, id, 2, ps[1])).status, 413, "last part too long");
  assert.equal((await part(keyA, id, 3, ps[2])).status, 416, "past the end");
  assert.equal((await part(keyB, id, 0, ps[0])).status, 404, "another device's upload");
  assert.equal((await commit(keyB, id)).status, 404);
  assert.equal((await part(keyA, id, 0, ps[0])).status, 204);
  assert.equal((await part(keyA, id, 1, ps[1])).status, 204);
  r = await commit(keyA, id);
  assert.equal(r.status, 422);
  assert.equal(r.json.error, "incomplete");
  assert.equal((await part(keyA, id, 2, ps[2])).status, 204);
  assert.equal((await commit(keyA, id)).status, 201);
});

test("a part is stored only with its declared sha256; a mismatch answers 400 and stores nothing", async () => {
  const data = save(6 * MB);
  const ps = partsOf(data);
  const wrong = new Uint8Array(ps[1]);
  wrong[5] ^= 1;
  const b = await begin(keyA, blobPath("5"), data);
  const id = b.json.id;
  // bytes that don't match their declared sha256, with the declared one in X-Sha256
  let r = await part(keyA, id, 1, wrong, undefined, await sha256(ps[1]));
  assert.equal(r.status, 400);
  assert.equal(r.json.error, "bad_sha256");
  // X-Sha256 that is not the declared one (missing, or another part's)
  assert.equal((await part(keyA, id, 1, wrong)).json.error, "bad_sha256");
  assert.equal((await call("PUT", `/v1/upload/${id}/1`, { key: keyA, raw: ps[1] })).json.error, "bad_sha256", "no X-Sha256");
  assert.equal((await part(keyA, id, 1, ps[1], undefined, await sha256(ps[0]))).status, 400);
  // nothing was stored: the commit misses that part
  assert.equal((await part(keyA, id, 0, ps[0])).status, 204);
  r = await commit(keyA, id);
  assert.equal(r.status, 422);
  assert.equal(r.json.error, "incomplete");
  assert.equal((await get(keyA, blobPath("5"))).status, 404);
  // the right bytes still go in; upper-case hex in the header is fine
  assert.equal((await part(keyA, id, 1, ps[1], undefined, (await sha256(ps[1])).toUpperCase())).status, 204);
  assert.equal((await commit(keyA, id)).status, 201);
  assert.ok(Buffer.from((await get(keyB, blobPath("5"))).bytes).equals(Buffer.from(data)));
});

test("a part once stored stays: a resent part never replaces it", async () => {
  // 8 MB: an exact multiple of the part size, two full parts
  const data = save(2 * PART);
  const path = blobPath("7");
  const b = await begin(keyA, path, data);
  const ps = partsOf(data);
  assert.equal(ps.length, 2);
  assert.equal((await part(keyA, b.json.id, 0, ps[0])).status, 204);
  assert.equal((await part(keyA, b.json.id, 1, ps[1])).status, 204);
  // the same part again: taken (a retry) but not written again; other bytes are refused
  assert.equal((await part(keyA, b.json.id, 1, ps[1])).status, 204);
  const other = new Uint8Array(ps[1]);
  other.fill(9, 0, 1000);
  assert.equal((await part(keyA, b.json.id, 1, other, undefined, await sha256(ps[1]))).status, 400);
  assert.equal((await commit(keyA, b.json.id)).status, 201);
  const r = await download(keyB, path);
  assert.equal(r.parts, 2);
  assert.ok(r.bytes.equals(Buffer.from(data)));
});

test("concurrent commits for one path: exactly one wins, the file is the winner's", async () => {
  for (let round = 0; round < 3; round++) {
    const path = `worlds/W6/blobs/${String(round).repeat(64)}.save`;
    const da = save(5 * MB);
    const db = save(5 * MB);
    db.fill(7, 100, 200);
    const ia = (await begin(keyA, path, da)).json.id;
    const ib = (await begin(keyB, path, db)).json.id;
    for (const [k, id, d] of [[keyA, ia, da], [keyB, ib, db]]) {
      const ps = partsOf(d);
      for (let n = 0; n < ps.length; n++) assert.equal((await part(k, id, n, ps[n])).status, 204);
    }
    const [ra, rb] = await Promise.all([commit(keyA, ia), commit(keyB, ib)]);
    assert.deepEqual([ra.status, rb.status].sort(), [201, 409]);
    const winner = ra.status === 201 ? da : db;
    assert.ok(Buffer.from((await download(keyA, path)).bytes).equals(Buffer.from(winner)));
  }
  // a single PUT and a commit race the same way
  const path = `worlds/W6/blobs/${"9".repeat(64)}.save`;
  const d = save(5 * MB);
  const id = (await begin(keyA, path, d)).json.id;
  for (const [n, p] of partsOf(d).entries()) await part(keyA, id, n, p);
  const [rc, rp] = await Promise.all([commit(keyA, id), put(keyB, path, save(100))]);
  assert.deepEqual([rc.status, rp.status].sort(), [201, 409]);
});

// A crew Worker with a short upload life and a small storage (test bindings).
async function smallCrew(bindings) {
  const m = fresh(bindings);
  await m.ready;
  const r = await call("POST", "/v1/setup", { on: m, headers: { "X-Setup-Secret": SECRET }, body: { device: A, name: "Anna", crew_name: "Tiny" } });
  return { m, key: r.json.key };
}

test("abandoned uploads expire, and their space is freed without further requests", async () => {
  const { m, key } = await smallCrew({ TEST_UPLOAD_TTL_MS: "300", TEST_STORAGE_BYTES: String(7 * MB) });
  try {
    const data = save(9 * MB);
    let b = await begin(key, blobPath("a"), data, {}, m);
    await new Promise((r) => setTimeout(r, 500));
    assert.equal((await part(key, b.json.id, 0, partsOf(data)[0], m)).status, 404, "expired");
    // an abandoned upload with a part in it: the alarm drops it about a second after it expires
    b = await begin(key, blobPath("b"), data, {}, m);
    assert.equal((await part(key, b.json.id, 0, partsOf(data)[0], m)).status, 204);
    assert.equal((await put(key, blobPath("c"), save(4 * MB), "new", m)).status, 507, "storage holds the abandoned part");
    await new Promise((r) => setTimeout(r, 2500));
    assert.equal((await put(key, blobPath("c"), save(4 * MB), "new", m)).status, 201, "space freed");
  } finally {
    await m.dispose();
  }
});

test("a full storage answers 507 storage_full for single writes, parts and commits", async () => {
  const { m, key } = await smallCrew({ TEST_STORAGE_BYTES: String(10 * MB) });
  try {
    let r = await put(key, blobPath("a"), save(11 * MB), "new", m);
    assert.equal(r.status, 507);
    assert.equal(r.json.error, "storage_full");
    const data = save(9 * MB);
    const b = await begin(key, blobPath("b"), data, {}, m);
    const ps = partsOf(data);
    for (let n = 0; n < ps.length; n++) assert.equal((await part(key, b.json.id, n, ps[n], m)).status, 204);
    // the commit needs no room of its own: it links the parts, it doesn't copy them
    assert.equal((await commit(key, b.json.id, m)).status, 201);
    // parts beyond the room are refused
    const b2 = await begin(key, blobPath("c"), save(5 * MB), {}, m);
    r = await part(key, b2.json.id, 0, partsOf(save(5 * MB))[0], m);
    assert.equal(r.status, 507);
    assert.equal(r.json.error, "storage_full");
    // reads still work when full
    assert.equal((await call("GET", "/v1/list?prefix=", { key, on: m })).status, 200);
  } finally {
    await m.dispose();
  }
});

const usage = (key, on) => call("GET", "/v1/usage", { key, on });

test("a commit links the staged parts: no copy, the storage holds the file once", async () => {
  const { m, key } = await smallCrew({});
  try {
    const data = save(9 * MB + 7);
    const b = await begin(key, blobPath("a"), data, {}, m);
    for (const [n, p] of partsOf(data).entries()) assert.equal((await part(key, b.json.id, n, p, m)).status, 204);
    const before = (await usage(key, m)).json;
    assert.equal(before.staged_bytes, data.length);
    assert.equal(before.used_bytes, data.length);
    assert.equal((await commit(key, b.json.id, m)).status, 201);
    const after = (await usage(key, m)).json;
    assert.equal(after.staged_bytes, 0);
    assert.equal(after.used_bytes, data.length);
    assert.ok(after.database_bytes < before.database_bytes + MB, `${before.database_bytes} -> ${after.database_bytes}`);
    const r = await download(key, blobPath("a"), m);
    assert.ok(r.bytes.equals(Buffer.from(data)));
  } finally {
    await m.dispose();
  }
});

test("the expiry alarm keeps a committed upload's pieces and drops an abandoned one's", async () => {
  const { m, key } = await smallCrew({ TEST_UPLOAD_TTL_MS: "300" });
  try {
    const data = save(9 * MB);
    assert.equal((await upload(key, blobPath("a"), data, m)).status, 201);
    const b = await begin(key, blobPath("b"), data, {}, m);
    assert.equal((await part(key, b.json.id, 0, partsOf(data)[0], m)).status, 204);
    await new Promise((r) => setTimeout(r, 2500));
    const u = (await usage(key, m)).json;
    assert.equal(u.staged_bytes, 0, "the abandoned upload is gone");
    assert.equal(u.used_bytes, data.length);
    assert.ok((await download(key, blobPath("a"), m)).bytes.equals(Buffer.from(data)), "the committed file is whole");
    assert.ok(Buffer.from((await call("GET", `/v1/file?path=${encodeURIComponent(blobPath("a"))}`, { key, on: m })).bytes).equals(Buffer.from(data)));
  } finally {
    await m.dispose();
  }
});

test("deleting (pruning) a file frees its pieces, linked or written whole", async () => {
  const { m, key } = await smallCrew({ TEST_STORAGE_BYTES: String(10 * MB) });
  try {
    const data = save(9 * MB);
    for (let round = 0; round < 3; round++) {
      assert.equal((await upload(key, blobPath("a"), data, m)).status, 201, `round ${round}`);
      assert.equal((await call("DELETE", `/v1/file?path=${encodeURIComponent(blobPath("a"))}`, { key, on: m })).status, 204);
      // without the space back the next round would be refused as full
    }
    assert.equal((await put(key, blobPath("b"), data, "new", m)).status, 201);
    assert.equal((await call("DELETE", `/v1/file?path=${encodeURIComponent(blobPath("b"))}`, { key, on: m })).status, 204);
    assert.equal((await upload(key, blobPath("c"), data, m)).status, 201);
    const u = (await usage(key, m)).json;
    assert.equal(u.used_bytes, data.length);
    assert.deepEqual(u.worlds, [{ world: "W5", bytes: data.length }]);
  } finally {
    await m.dispose();
  }
});

test("usage: managers only; bytes of every stored file and upload, the biggest worlds first", async () => {
  const { m, key } = await smallCrew({});
  try {
    const j = await call("POST", "/v1/join", { on: m, body: { join_code: (await call("GET", "/v1/invite", { key, on: m })).json.join_code, device: B, name: "Ben" } });
    const member = j.json.key;
    assert.equal((await usage(member, m)).status, 403);
    assert.equal((await usage(undefined, m)).status, 401);
    let u = (await usage(key, m)).json;
    assert.equal(u.worlds.length, 0);
    const crewJson = (await call("GET", "/v1/list?prefix=", { key, on: m })).json.files.reduce((n, f) => n + f.size, 0);
    assert.equal(u.used_bytes, crewJson);
    // two versions of one world (one whole, one in parts) and a small world with its JSON
    assert.equal((await put(key, "worlds/big/blobs/" + "1".repeat(64) + ".save", save(3 * MB), "new", m)).status, 201);
    assert.equal((await upload(key, "worlds/big/blobs/" + "2".repeat(64) + ".save", save(5 * MB), m)).status, 201);
    assert.equal((await put(key, "worlds/small/world.json", enc('{"name":"x"}'), "new", m)).status, 201);
    assert.equal((await put(key, "worlds/small/blobs/" + "3".repeat(64) + ".save", save(1000), "new", m)).status, 201);
    // an upload in progress counts as used, but not for a world
    const data = save(6 * MB);
    const b = await begin(key, "worlds/small/blobs/" + "4".repeat(64) + ".save", data, {}, m);
    assert.equal((await part(key, b.json.id, 0, partsOf(data)[0], m)).status, 204);
    u = (await usage(key, m)).json;
    assert.deepEqual(u.worlds, [{ world: "big", bytes: 8 * MB }, { world: "small", bytes: 1000 + 12 }]);
    assert.equal(u.staged_bytes, PART);
    assert.equal(u.used_bytes, crewJson + 8 * MB + 1012 + PART);
    assert.ok(u.database_bytes >= u.used_bytes);
  } finally {
    await m.dispose();
  }
});

// A copy of the Worker that counts the rows its SQL statements read (the free plan allows
// 5 million a day); GET /v1/test-rows answers the count since the last call.
async function countingCrew() {
  const src = readFileSync(new URL("../src/worker.js", import.meta.url), "utf8");
  const anchor = "    this.sql = ctx.storage.sql;\n";
  const route = '    if (p === "/v1/usage" && m === "GET")';
  assert.ok(src.includes(anchor) && src.includes(route), "the Worker changed: update countingCrew");
  const counted = src
    .replace(anchor, `    const raw = ctx.storage.sql;
    this.rowsRead = 0;
    this.sql = { get databaseSize() { return raw.databaseSize; }, exec: (...a) => {
      const c = raw.exec(...a); const rows = c.toArray(); this.rowsRead += c.rowsRead;
      return { toArray: () => rows, one: () => rows[0], [Symbol.iterator]: () => rows[Symbol.iterator](), rowsWritten: c.rowsWritten };
    } };
`)
    .replace(route, '    if (p === "/v1/test-rows") { const n = this.rowsRead; this.rowsRead = 0; return json(200, { n }); }\n' + route);
  const m = new Miniflare(convertV4MiniflareOptions({
    modules: true, script: counted, compatibilityDate: "2025-06-01",
    durableObjects: { CREW: { className: "Crew", useSQLite: true } }, bindings: { SETUP_SECRET: SECRET },
  }));
  await m.ready;
  const key = (await call("POST", "/v1/setup", { on: m, headers: { "X-Setup-Secret": SECRET }, body: { device: A, name: "Anna", crew_name: "Rows" } })).json.key;
  return { m, key, rows: async () => (await call("GET", "/v1/test-rows", { key, on: m })).json.n };
}

test("usage reads each file's row, not every stored piece", async () => {
  const { m, key, rows } = await countingCrew();
  try {
    assert.equal((await put(key, "worlds/W1/world.json", enc('{"name":"x"}'), "new", m)).status, 201);
    await rows();
    assert.equal((await usage(key, m)).status, 200);
    const small = await rows();
    // one more file of 25 pieces, linked from its upload
    assert.equal((await upload(key, blobPath("a"), save(25 * MB), m)).status, 201);
    await rows();
    assert.equal((await usage(key, m)).status, 200);
    const big = await rows();
    assert.ok(big - small <= 5, `usage read ${small} rows, then ${big} with one more file of 25 pieces`);
  } finally {
    await m.dispose();
  }
});

test("bodies without a Content-Length are counted while read and refused past their limit", async () => {
  let sent = 0;
  const stream = (size, chunk = 64 * 1024) => {
    sent = 0;
    return new ReadableStream({
      pull(c) {
        if (sent >= size) return c.close();
        const n = Math.min(chunk, size - sent);
        const b = new Uint8Array(n);
        if (sent === 0) b.set(enc("DIGSAVEG").subarray(0, n));
        sent += n;
        c.enqueue(b);
      },
    });
  };
  const send = (method, path, body, headers = {}) =>
    mf.dispatchFetch(BASE + path, { method, headers: { Authorization: `Bearer ${keyA}`, ...headers }, body, duplex: "half" });
  // a JSON file past 64 KB, a save past 20 MB in one request, a part past its length
  let r = await send("PUT", `/v1/file?path=${encodeURIComponent("worlds/W7/name/a.json")}&mode=new`, stream(64 * 1024 + 1));
  assert.equal(r.status, 413);
  r = await send("PUT", `/v1/file?path=${encodeURIComponent(blobPath("8"))}&mode=new`, stream(20 * MB + 1));
  assert.equal(r.status, 413);
  // reading stops at the limit: a much larger body is not read to its end
  r = await send("PUT", `/v1/file?path=${encodeURIComponent(blobPath("8"))}&mode=new`, stream(400 * MB));
  assert.equal(r.status, 413);
  assert.ok(sent < 40 * MB, `read ${sent} bytes`);
  assert.equal((await get(keyA, blobPath("8"))).status, 404);
  const data = save(5 * MB);
  const b = await begin(keyA, blobPath("8"), data);
  r = await send("PUT", `/v1/upload/${b.json.id}/0`, stream(PART + 1), { "X-Sha256": await sha256(partsOf(data)[0]) });
  assert.equal(r.status, 413);
  // the public join endpoint reads JSON the same way
  r = await mf.dispatchFetch(BASE + "/v1/join", { method: "POST", body: stream(64 * 1024 + 1), duplex: "half" });
  assert.equal(r.status, 413);
  // within the limit, a streamed body is taken
  r = await send("PUT", `/v1/file?path=${encodeURIComponent(blobPath("9"))}&mode=new`, stream(2 * MB));
  assert.equal(r.status, 201);
  assert.equal((await get(keyA, blobPath("9"))).bytes.length, 2 * MB);
});

test("a version-2 crew's files stay readable after the update to version 3, and can be pruned", async () => {
  const m = fresh({}, "./fixtures/worker-v2.js");
  await m.ready;
  try {
    assert.equal((await call("GET", "/v1/health", { on: m })).json.version, 2);
    const key = (await call("POST", "/v1/setup", { on: m, headers: { "X-Setup-Secret": SECRET }, body: { device: A, name: "Anna", crew_name: "Old" } })).json.key;
    const old = save(9 * MB + 3);
    const p1 = "worlds/W1/blobs/" + "1".repeat(64) + ".save";
    const p2 = "worlds/W1/blobs/" + "2".repeat(64) + ".save";
    assert.equal((await put(key, p1, old, "new", m)).status, 201);
    assert.equal((await put(key, p2, save(2 * MB), "new", m)).status, 201);
    assert.equal((await put(key, "worlds/W1/world.json", enc('{"name":"Valley"}'), "new", m)).status, 201);
    // the creator's app replaces the code; the Durable Object and its data stay
    await m.setOptions(options({}));
    assert.equal((await call("GET", "/v1/health", { on: m })).json.version, 3);
    assert.ok(Buffer.from((await call("GET", `/v1/file?path=${encodeURIComponent(p1)}`, { key, on: m })).bytes).equals(Buffer.from(old)));
    assert.ok((await download(key, p1, m)).bytes.equals(Buffer.from(old)));
    assert.equal((await call("GET", "/v1/list?prefix=worlds/W1/", { key, on: m })).json.files.length, 3);
    let u = (await usage(key, m)).json;
    assert.deepEqual(u.worlds, [{ world: "W1", bytes: old.length + 2 * MB + 17 }]);
    // pruning an old file frees it; new saves go in parts next to the old ones
    assert.equal((await call("DELETE", `/v1/file?path=${encodeURIComponent(p2)}`, { key, on: m })).status, 204);
    const p3 = "worlds/W1/blobs/" + "3".repeat(64) + ".save";
    const fresh3 = save(6 * MB);
    assert.equal((await upload(key, p3, fresh3, m)).status, 201);
    u = (await usage(key, m)).json;
    assert.equal(u.worlds[0].bytes, old.length + fresh3.length + 17);
    assert.ok((await download(key, p3, m)).bytes.equals(Buffer.from(fresh3)));
    // and a later restart (a new constructor run) changes nothing
    await m.setOptions(options({}));
    assert.ok((await download(key, p1, m)).bytes.equals(Buffer.from(old)));
    assert.ok((await download(key, p3, m)).bytes.equals(Buffer.from(fresh3)));
  } finally {
    await m.dispose();
  }
});

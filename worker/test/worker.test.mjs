// Worker tests on Miniflare (local workerd with SQLite Durable Objects): `npm test`.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { Miniflare, convertV4MiniflareOptions } from "miniflare";
import { fileURLToPath } from "node:url";

const SECRET = "test-setup-secret";
const BASE = "http://crew.test";
const A = "AAAAAAAAAAAAAAAAAAAAAAAAAA"; // creator
const B = "BBBBBBBBBBBBBBBBBBBBBBBBBB";
const C = "CCCCCCCCCCCCCCCCCCCCCCCCCC";
const SHA = "a".repeat(64);

let mf;
let keyA, keyB, keyC, code;

function fresh() {
  return new Miniflare(
    convertV4MiniflareOptions({
      modules: true,
      scriptPath: fileURLToPath(new URL("../src/worker.js", import.meta.url)),
      compatibilityDate: "2025-06-01",
      durableObjects: { CREW: { className: "Crew", useSQLite: true } },
      bindings: { SETUP_SECRET: SECRET },
    }),
  );
}

async function call(method, path, { key, body, headers = {}, raw } = {}) {
  const h = { ...headers };
  if (key) h.Authorization = `Bearer ${key}`;
  let b;
  if (raw !== undefined) b = raw;
  else if (body !== undefined) {
    b = JSON.stringify(body);
    h["Content-Type"] = "application/json";
  }
  const res = await mf.dispatchFetch(BASE + path, { method, headers: h, body: b });
  const buf = new Uint8Array(await res.arrayBuffer());
  let json = null;
  try {
    json = JSON.parse(new TextDecoder().decode(buf));
  } catch (_) {}
  return { status: res.status, json, bytes: buf };
}

const put = (key, path, data, mode = "new") =>
  call("PUT", `/v1/file?path=${encodeURIComponent(path)}&mode=${mode}`, { key, raw: data });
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

test("health reports the Worker version", async () => {
  const r = await call("GET", "/v1/health");
  assert.equal(r.json.version, 2);
});

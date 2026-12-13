// In-browser stand-in for the Tauri commands and events (no `window.__TAURI__`): the same mock data
// as the Rust mock (mock-state.json), with the same kinds of actions. For checking the screens in a browser.
import { baseState, scenario, PROTO_NOW, type UiPatch } from './scenarios';
import { pinNow } from './format';
import type { ActionError, AppState, CrewView, JoinPreview, Progress, Settings, UpdateStatus, WorldView } from './types';

type Handler = (payload: unknown) => void;
const handlers: Record<string, Handler[]> = {};
let st: AppState = baseState();
let uiPatch: UiPatch = {};
let counter = 0;
let up: UpdateStatus = { mode: 'automatic', version: '0.1.0', ready: null, checking: false, waiting: false, outcome: null };

export function initBridge(show: string | null): UiPatch {
  pinNow(PROTO_NOW);
  const sc = scenario(show ?? 'all');
  st = sc.state; uiPatch = sc.ui;
  // ?update=ready|waiting|tell_me|off|failed|latest: the Updates section and the bar in their states
  const u = new URLSearchParams(location.search).get('update');
  up = { mode: 'automatic', version: '0.1.0', ready: null, checking: false, waiting: false, outcome: null };
  if (u === 'ready' || u === 'waiting') up.ready = '0.2.0';
  if (u === 'waiting') up.waiting = true;
  if (u === 'tell_me') { up.mode = 'tell_me'; up.ready = '0.2.0'; }
  if (u === 'off') up.mode = 'off';
  if (u === 'failed') up.outcome = 'failed';
  if (u === 'latest') up.outcome = 'up_to_date';
  return uiPatch;
}
export function listen(event: string, cb: Handler): () => void {
  (handlers[event] ??= []).push(cb);
  return () => { handlers[event] = handlers[event].filter((h) => h !== cb); };
}
function emit(event: string, payload: unknown) { (handlers[event] ?? []).forEach((h) => h(payload)); }
function push() { emit('state', JSON.parse(JSON.stringify(st))); }
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const fail = (e: ActionError) => Promise.reject(e);
const slug = (n: string) => n.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
const world = (id: string): WorldView => { const w = st.worlds.find((x) => x.world === id); if (!w) throw { kind: 'other', detail: 'unknown world' }; return w; };
const crew = (id: string): CrewView => { const c = st.crews.find((x) => x.crew === id); if (!c) throw { kind: 'other', detail: 'unknown crew' }; return c; };
const progress = (op: string, step: string, fraction: number) => emit('progress', { op, step, fraction } as Progress);

function addCrew(name: string, kind: CrewView['kind'], link: string): string {
  const me = st.crews[0]?.members.find((m) => m.is_me) ?? { device: st.device, name: st.me, is_me: true, manager: true, online: true, last_seen: null, platform: 'windows', game_version: st.game.version, update_waiting: false, mods: st.game.mods, playing: null };
  st.crews.push({ crew: `${slug(name)}-${++counter}`, name, kind, me_manager: true, members: [{ ...me, is_me: true, manager: true } as never], differences: [], invite_link: link, created_by: me.name });
  return link;
}

export async function invoke<T>(cmd: string, a: Record<string, any> = {}): Promise<T> {
  const out = await run(cmd, a);
  return out as T;
}

async function run(cmd: string, a: Record<string, any>): Promise<unknown> {
  switch (cmd) {
    case 'get_state': return JSON.parse(JSON.stringify(st));
    case 'dev_build': return true;
    case 'token_page_url': return 'https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%2C%7B%22key%22%3A%22account_settings%22%2C%22type%22%3A%22read%22%7D%5D&accountId=%2A&zoneId=all&name=Dirt%20Town%20Sync';
    case 'rename_world': { const n = String(a.name).trim(); if (!n || n.length > 60) return fail({ kind: 'other', detail: 'name' }); const w = world(a.world); w.name = n; w.name_is_suggested = false; push(); return; }
    case 'share_world': {
      const w = world(a.world); w.shared = true; w.crew = a.crew; w.state = { kind: 'sending', fraction: 0.1 }; push();
      await wait(1800); if (w.state.kind === 'sending') w.state = { kind: 'up_to_date' }; push(); return;
    }
    case 'stop_sharing': { const w = world(a.world); w.shared = false; w.crew = null; w.state = { kind: 'only_here' }; push(); return; }
    case 'remove_world': { const w = world(a.world); if (w.state.kind !== 'deleted_in_game') return fail({ kind: 'not_allowed' }); st.worlds = st.worlds.filter((x) => x !== w); push(); return; }
    case 'restore_version': {
      const w = world(a.world); const v = w.versions.find((x) => x.id === a.version); if (!v) return fail({ kind: 'other', detail: 'version missing' });
      const c: WorldView = JSON.parse(JSON.stringify(w)); c.world = `${w.world}-restored-${++counter}`; c.name = `${w.name} (earlier version)`; c.name_is_suggested = false;
      c.shared = false; c.crew = null; c.state = { kind: 'only_here' }; c.fork = null; c.play_ticks = v.play_ticks;
      c.last_played = { at: v.at, by: v.by ?? '', with: v.with, hosted: false }; c.versions = [{ ...v, current: true, on_this_pc: true, in_crew: false }];
      st.worlds.splice(st.worlds.indexOf(w) + 1, 0, c); push(); return;
    }
    case 'take_over': { const w = world(a.world); if (w.state.kind !== 'stopped_responding') return fail({ kind: 'not_allowed' }); w.state = { kind: 'you_are_playing' }; push(); return; }
    case 'choose_version': {
      const w = world(a.world); if (!w.fork) return fail({ kind: 'other', detail: 'no fork' });
      const other = w.fork.heads.find((h) => h.id !== a.head); w.fork = null; w.state = { kind: 'up_to_date' };
      w.versions.forEach((v) => (v.current = v.id === a.head));
      if (other) {
        const c: any = JSON.parse(JSON.stringify(w)); c.world = `${w.world}-copy`; c.name = `${w.name} (${other.by}’s copy)`;
        c.play_ticks = other.play_ticks; c.versions = w.versions.filter((v) => v.id === other.id).map((v) => ({ ...v, current: true }));
        c.last_played = { at: other.at, by: other.by, with: [], hosted: false }; c.copy_of = { world: w.world, head: other.id, by: other.by };
        st.worlds.push(c);
      }
      push(); return;
    }
    case 'create_crew_cloudflare': {
      const name = String(a.name).trim(); const token = String(a.apiToken ?? '').trim();
      if (!name || name.length > 40) return fail({ kind: 'other', detail: 'name' });
      if (token === '' || token === 'bad') return fail({ kind: 'other', detail: 'cloudflare_bad_token' });
      if (token === 'noperm') return fail({ kind: 'other', detail: 'cloudflare_missing_permission:Workers Scripts Edit' });
      if (token === 'slow') return fail({ kind: 'other', detail: 'cloudflare_not_answering' });
      if (token === 'fail') return fail({ kind: 'store', detail: 'Network' });
      for (const [s, f] of [['checking_token', 0.1], ['uploading', 0.35], ['starting', 0.65], ['ready', 0.95]] as const) { progress('create_crew', s, f); await wait(900); }
      progress('create_crew', 'ready', 1);
      const link = addCrew(name, 'cloudflare', `dirttown-sync://join/cf/${slug(name)}.example.workers.dev#k7Qp2vXe9LmR4tZa`); push(); return link;
    }
    case 'create_crew_folder': {
      const name = String(a.name).trim(); if (!name || !String(a.folder).trim()) return fail({ kind: 'other', detail: 'name and folder' });
      const link = addCrew(name, 'folder', `dirttown-sync://join/folder?path=${slug(String(a.folder))}#k7Qp2vXe9LmR4tZa`); push(); return link;
    }
    case 'preview_join': {
      const l = String(a.link).trim(); if (!l.includes('join')) return fail({ kind: 'bad_link' });
      if (l.includes('expired')) return fail({ kind: 'store', detail: 'Unauthorized' }); if (l.includes('offline')) return fail({ kind: 'store', detail: 'Network' });
      return { crew_name: 'Weekend Builders', members: ['Frieda', 'Jonas', 'Mira'], worlds: 3 } as JoinPreview;
    }
    case 'join_crew': {
      if (!String(a.link).includes('join')) return fail({ kind: 'bad_link' });
      if (st.crews.some((c) => c.name === 'Weekend Builders')) return fail({ kind: 'other', detail: 'already in this crew' });
      const members = ['Frieda', 'Jonas', 'Mira'].map((n, i) => ({ device: `${slug(n)}-pc`, name: n, is_me: false, manager: i === 0, online: i === 1, last_seen: null, platform: 'windows', game_version: '0.2.0', update_waiting: false, mods: st.game.mods, playing: null }));
      members.push({ device: st.device, name: st.me, is_me: true, manager: false, online: true, last_seen: null, platform: 'windows', game_version: '0.2.0', update_waiting: false, mods: st.game.mods, playing: null });
      st.crews.push({ crew: `weekend-builders-${++counter}`, name: 'Weekend Builders', kind: 'cloudflare', me_manager: false, members, differences: [], invite_link: null }); push(); return;
    }
    case 'leave_crew': {
      crew(a.crew); st.crews = st.crews.filter((c) => c.crew !== a.crew);
      for (const w of st.worlds) if (w.crew === a.crew) { w.shared = false; w.crew = null; w.state = { kind: 'only_here' }; w.fork = null; }
      push(); return;
    }
    case 'renew_invite': { const c = crew(a.crew); if (!c.me_manager) return fail({ kind: 'not_allowed' }); c.invite_link = `dirttown-sync://join/cf/${slug(c.name)}.example.workers.dev#n${++counter}Rz4mWq8LxK2vYb`; push(); return c.invite_link; }
    case 'make_manager': { const c = crew(a.crew); if (!c.me_manager) return fail({ kind: 'not_allowed' }); const m = c.members.find((x) => x.device === a.device); if (!m) return fail({ kind: 'other', detail: 'member' }); m.manager = true; push(); return; }
    case 'step_down': {
      const c = crew(a.crew); if (c.members.filter((m) => m.manager).length < 2) return fail({ kind: 'not_allowed' });
      const me = c.members.find((m) => m.is_me); if (me) me.manager = false; c.me_manager = false; c.invite_link = null; push(); return;
    }
    case 'remove_member': {
      const c = crew(a.crew); if (!c.me_manager) return fail({ kind: 'not_allowed' });
      const m = c.members.find((x) => x.device === a.device); if (!m) return fail({ kind: 'other', detail: 'member' });
      if (m.is_me || (m.manager && c.members.filter((x) => x.manager).length < 2)) return fail({ kind: 'not_allowed' });
      c.members = c.members.filter((x) => x.device !== a.device); c.differences = c.differences.filter((d) => d.device !== a.device); push(); return;
    }
    case 'dismiss_notice': st.notices = st.notices.filter((n) => n.id !== a.id); push(); return;
    case 'get_update_status': return { ...up };
    case 'set_update_mode': up = { ...up, mode: a.mode }; emit('update', { ...up }); return { ...up };
    case 'check_updates_now': {
      up = { ...up, checking: true, outcome: null }; emit('update', { ...up }); await wait(900);
      up = { ...up, checking: false, outcome: 'up_to_date' }; emit('update', { ...up }); return { ...up };
    }
    case 'restart_now': up = { ...up, waiting: true }; emit('update', { ...up }); return { ...up };
    case 'set_settings': st.settings = a.settings as Settings; push(); return;
  }
  return fail({ kind: 'other', detail: `unknown command ${cmd}` });
}

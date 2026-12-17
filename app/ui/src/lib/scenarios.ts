// Browser preview only: the prototype's screens as variations of the mock state (mock-state.json),
// reachable with ?show=<name> using the prototype's names where they exist.
import base from '../../../src-tauri/mock-state.json';
import type { AppState, WorldView, Notice } from './types';

export interface UiPatch {
  page?: 'home' | 'detail' | 'crew' | 'create' | 'settings' | 'fork';
  sel?: string;
  rename?: boolean;
  dialog?: unknown;
  step?: string;
  bars?: unknown[];
  joined?: { crew: string; total: number } | null;
  crewKind?: string;
  progress?: number;
  toast?: string;
  /** Opens "Report a problem or idea" with this text; `sent` shows it sent. */
  report?: { text: string; sent?: boolean };
}

const clone = <T>(x: T): T => JSON.parse(JSON.stringify(x));
const Z = (day: number, hh: number, mm: number) => {
  let h = hh - 1, d = day; if (h < 0) { h += 24; d -= 1; }
  return `2026-12-${String(d).padStart(2, '0')}T${String(h).padStart(2, '0')}:${String(mm).padStart(2, '0')}:00Z`;
};
const pt = (h: number, m: number) => (h * 3600 + m * 60) * 60;
/** The prototype's "now": Sun 13 Dec 2026, 11:20 (local time of the machine that views it). */
export const PROTO_NOW = new Date(2026, 11, 13, 11, 20, 0).getTime();

export function baseState(): AppState { return clone(base) as unknown as AppState; }

function pick(s: AppState, ids: string[]) {
  s.worlds = ids.map((id) => s.worlds.find((w) => w.world === id)!).filter(Boolean);
}
function w(s: AppState, id: string): WorldView { return s.worlds.find((x) => x.world === id)!; }
function homeBase(): AppState { const s = baseState(); pick(s, ['w-sand', 'w-solo', 'w-road', 'w-river']); return s; }

function firstStart(s: AppState): AppState {
  s.crews = [];
  const names: Record<string, [string, string]> = { 'w-sand': ['Flower Hill · started 7 Dec', ''], 'w-solo': ['Flower Hill · started 10 Dec', ''], 'w-road': ['Valley · started 29 Nov', ''], 'w-river': ['Valley · started 4 Dec', ''] };
  s.worlds = s.worlds.filter((x) => names[x.world]);
  for (const x of s.worlds) {
    x.name = names[x.world][0]; x.name_is_suggested = true; x.shared = false; x.crew = null; x.state = { kind: 'only_here' };
    x.versions = x.versions.map((v) => ({ ...v, in_crew: false, on_this_pc: true }));
  }
  return s;
}

function asFinn(s: AppState): AppState {
  s.me = 'Finn'; s.device = 'finn-pc';
  const c = s.crews[0];
  for (const m of c.members) m.is_me = false;
  c.members.find((m) => m.name === 'Paul')!.manager = true;
  c.members.push({ device: 'finn-pc', name: 'Finn', is_me: true, manager: false, online: true, last_seen: Z(13, 11, 5), platform: 'windows', game_version: '0.2.0', update_waiting: false, mods: base.crews[0].members[0].mods as never, playing: null });
  c.me_manager = false; c.invite_link = null; c.differences = []; c.storage = null;
  for (const m of c.members) { m.update_waiting = false; m.mods = base.crews[0].members[0].mods as never; m.playing = null; }
  s.game.account_id = 'FinnBuilds';
  return s;
}

export function scenario(show: string): { state: AppState; ui: UiPatch } {
  let s = homeBase();
  const ui: UiPatch = {};
  const crewReady = (x: AppState) => { x.crews[0].differences = []; for (const m of x.crews[0].members) { m.update_waiting = false; m.mods = base.crews[0].members[0].mods as never; } };
  const stale = (x: AppState) => {
    const r = w(x, 'w-road');
    r.state = { kind: 'stopped_responding', device: 'anna-pc', name: 'Anna', silent_since: Z(13, 11, 17), free_at: Z(13, 11, 27) };
    r.last_played = { at: Z(13, 11, 13), by: 'Anna', with: ['Ben'], hosted: false }; r.play_ticks = pt(10, 26);
    r.game_row = { saved: 'VOR 7 MIN', size: '15 MB', play: '10 h 26 min' };
    r.versions[0] = { ...r.versions[0], at: Z(13, 11, 13), play_ticks: pt(10, 26) };
    x.crews[0].members[1].playing = null; x.crews[0].members[1].online = false;
    w(x, 'w-river').state = { kind: 'up_to_date' };
  };
  const forkRiver = (x: AppState) => {
    const r = w(x, 'w-river');
    r.state = { kind: 'two_versions' };
    r.versions = [
      { id: 'r-ben', at: Z(12, 21, 30), by: 'Ben', with: ['Chris'], play_ticks: pt(4, 10), on_this_pc: false, in_crew: true, current: false },
      { id: 'r-anna', at: Z(12, 22, 5), by: 'Anna', with: [], play_ticks: pt(3, 25), on_this_pc: false, in_crew: true, current: false },
      { id: 'r-base', at: Z(11, 20, 15), by: 'Paul', with: ['Ben'], play_ticks: pt(2, 45), on_this_pc: true, in_crew: true, current: false },
      { id: 'r-old', at: Z(7, 19, 40), by: 'Chris', with: [], play_ticks: pt(1, 30), on_this_pc: true, in_crew: true, current: false }];
    r.fork = { heads: [{ id: 'r-ben', by: 'Ben', at: Z(12, 21, 30), play_ticks: pt(4, 10) }, { id: 'r-anna', by: 'Anna', at: Z(12, 22, 5), play_ticks: pt(3, 25) }] };
  };
  const forkDone = (x: AppState) => {
    const r = w(x, 'w-river'); r.state = { kind: 'up_to_date' };
    const copy: WorldView & { copy_of?: unknown } = clone(r); copy.world = 'w-river-copy'; copy.name = 'Valley – river crossing (Anna’s copy)';
    copy.last_played = { at: Z(12, 22, 5), by: 'Anna', with: [], hosted: false }; copy.play_ticks = pt(3, 25); copy.size = 9_600_000; copy.game_row = { saved: 'GESTERN', size: '10 MB', play: '3 h 25 min' };
    copy.versions = [{ id: 'r-anna', at: Z(12, 22, 5), by: 'Anna', with: [], play_ticks: pt(3, 25), on_this_pc: false, in_crew: true, current: true }];
    copy.copy_of = { world: 'w-river', head: 'r-anna', by: 'Anna' };
    x.worlds.push(copy);
  };
  const warnWorld = (x: AppState, d: object) => {
    const r = w(x, 'w-river'); r.state = { kind: 'up_to_date' }; r.warnings = [d as never];
    (r as WorldView).versions = r.versions;
  };

  switch (show) {
    case 'home': s = baseState(); pick(s, ['w-sand', 'w-solo', 'w-road', 'w-river', 'w-quarry']); break;
    case 'two-playing': {
      const sd = w(s, 'w-sand'); sd.state = { kind: 'playing', device: 'dana-pc', name: 'Dana', since: Z(13, 11, 10) };
      sd.last_played = { at: Z(13, 11, 18), by: 'Dana', with: ['Emil'], hosted: false }; sd.play_ticks = pt(1, 31); sd.game_row = { saved: 'VOR 2 MIN', size: '8 MB', play: '1 h 31 min' };
      w(s, 'w-river').state = { kind: 'up_to_date' }; ui.sel = 'w-road'; break;
    }
    case 'you-playing': {
      const sd = w(s, 'w-sand'); sd.state = { kind: 'sending', fraction: 0.4 };
      w(s, 'w-river').state = { kind: 'waiting_for_game', from: 'Ben' };
      w(s, 'w-road').state = { kind: 'up_to_date' }; s.game.running = true; break;
    }
    case 'stale': stale(s); ui.sel = 'w-road'; break;
    case 'stale-confirm': stale(s); ui.sel = 'w-road'; ui.dialog = { kind: 'takeover', world: 'w-road' }; break;
    case 'stale-done': w(s, 'w-road').state = { kind: 'you_are_playing' }; w(s, 'w-river').state = { kind: 'up_to_date' }; ui.sel = 'w-road'; ui.bars = [{ kind: 'takenover', world: 'w-road' }]; break;
    case 'detail': ui.page = 'detail'; ui.sel = 'w-sand'; break;
    case 'detail-rename': ui.page = 'detail'; ui.sel = 'w-sand'; ui.rename = true; break;
    case 'detail-private': ui.page = 'detail'; ui.sel = 'w-solo'; break;
    case 'detail-restore': ui.page = 'detail'; ui.sel = 'w-sand'; ui.dialog = { kind: 'restore', world: 'w-sand', version: 'sand-3' }; break;
    case 'crew': ui.page = 'crew'; break;
    case 'crew-ready': crewReady(s); ui.page = 'crew'; break;
    case 'crew-member': s = asFinn(s); pick(s, ['w-sand', 'w-road', 'w-river']); crewReady(s); for (const x of s.worlds) x.state = { kind: 'up_to_date' }; ui.page = 'crew'; break;
    case 'crew-remove': ui.page = 'crew'; ui.dialog = { kind: 'remove', crew: 'sunday-diggers', device: 'ben-pc' }; break;
    case 'crew-make-manager': ui.page = 'crew'; ui.dialog = { kind: 'make_manager', crew: 'sunday-diggers', device: 'dana-pc' }; break;
    case 'crew-renew': ui.page = 'crew'; ui.dialog = { kind: 'renew', crew: 'sunday-diggers' }; break;
    case 'crew-renewed': ui.page = 'crew'; ui.bars = [{ kind: 'renewed', crew: 'sunday-diggers' }]; break;
    case 'crew-removed': {
      const c = s.crews[0]; c.members = c.members.filter((m) => m.name !== 'Ben'); c.differences = c.differences.filter((d) => d.name !== 'Ben');
      ui.page = 'crew'; ui.bars = [{ kind: 'removed_member', name: 'Ben' }]; break;
    }
    case 'crew-drive': s.crews[0].kind = 'one_drive'; s.crews[0].storage = null; ui.page = 'crew'; break;
    // how full the crew's storage is (managers only); nearly full from 80 %
    case 'crew-storage': s = baseState(); ui.page = 'crew'; break;
    case 'crew-storage-full': {
      s = baseState();
      s.crews[0].storage = { used_bytes: 931_000_000, limit_bytes: 1_000_000_000, biggest: [
        { name: 'Valley – quarry', bytes: 642_000_000 }, { name: 'Valley – the big road', bytes: 73_500_000 }, { name: 'Valley – river crossing', bytes: 29_700_000 }] };
      ui.page = 'crew'; break;
    }
    // the creator's app couldn't update the crew's storage
    case 'crew-storage-update-failed': s.crews[0].storage_update_failed = { kind: 'other', detail: 'cloudflare_bad_token' }; ui.page = 'crew'; break;
    // a failed update that a retry can fix (the preview's retry succeeds)
    case 'crew-storage-update-retry': s.crews[0].storage_update_failed = { kind: 'other', detail: 'cloudflare_not_answering' }; ui.page = 'crew'; break;
    case 'crew-renew-drive': s.crews[0].kind = 'one_drive'; ui.page = 'crew'; ui.dialog = { kind: 'renew', crew: 'sunday-diggers' }; break;
    case 'first': s = firstStart(s); break;
    case 'create': s = firstStart(s); ui.page = 'create'; ui.step = 'where'; break;
    case 'create-cf-account': s = firstStart(s); ui.page = 'create'; ui.step = 'cf-account'; break;
    case 'create-cf-token': s = firstStart(s); ui.page = 'create'; ui.step = 'cf-token'; break;
    case 'create-cf-paste': s = firstStart(s); ui.page = 'create'; ui.step = 'cf-paste'; break;
    case 'create-cf-setup': s = firstStart(s); ui.page = 'create'; ui.step = 'cf-setup'; ui.progress = 0.65; break;
    case 'create-name': s = firstStart(s); ui.page = 'create'; ui.step = 'name'; break;
    case 'create-done': ui.page = 'create'; ui.step = 'done'; break;
    case 'join-ask': {
      s = firstStart(s); s.me = 'Finn'; s.device = 'finn-pc'; s.worlds = []; s.game.account_id = 'FinnBuilds';
      ui.dialog = { kind: 'join', link: 'dirttown-sync://join/cf/sunday-diggers.example.workers.dev#k7Qp2vXe9LmR4tZa', preview: { crew_name: 'Sunday Diggers', members: ['Paul', 'Anna', 'Ben', 'Chris', 'Dana', 'Emil'], worlds: 3 } }; break;
    }
    case 'join-progress': {
      s = asFinn(s); pick(s, ['w-sand', 'w-road', 'w-river']);
      w(s, 'w-sand').state = { kind: 'receiving', from: 'Paul', fraction: 0.8 }; w(s, 'w-road').state = { kind: 'receiving', from: 'Anna', fraction: 0.35 }; w(s, 'w-river').state = { kind: 'receiving', from: 'Ben', fraction: 0 };
      crewReady(s); ui.joined = { crew: 'sunday-diggers', total: 3 }; break;
    }
    case 'join-done': {
      s = asFinn(s); pick(s, ['w-sand', 'w-road', 'w-river']); for (const x of s.worlds) x.state = { kind: 'up_to_date' };
      crewReady(s); ui.joined = { crew: 'sunday-diggers', total: 3 }; break;
    }
    case 'warn-playing': w(s, 'w-river').state = { kind: 'up_to_date' }; s.game.open_world = 'w-road'; ui.page = 'detail'; ui.sel = 'w-road'; break;
    case 'warn-mod': warnWorld(s, { kind: 'missing_mod', device: 'ben-pc', name: 'Ben', mod_name: 'Big Excavator', workshop_item: 3300001 }); ui.page = 'detail'; ui.sel = 'w-river'; break;
    case 'warn-modver': warnWorld(s, { kind: 'other_mod_version', device: 'ben-pc', name: 'Ben', mod_name: 'Road Kit', workshop_item: 3300002 }); ui.page = 'detail'; ui.sel = 'w-river'; break;
    case 'warn-oldgame': {
      warnWorld(s, { kind: 'older_game', device: 'ben-pc', name: 'Ben', has: '0.2.0', needs: '0.2.1' });
      w(s, 'w-river').state = { kind: 'cant_place', from: 'Ben', needs_update: true }; w(s, 'w-river').game_version = '0.2.1'; ui.page = 'detail'; ui.sel = 'w-river'; break;
    }
    case 'fork-list': forkRiver(s); ui.sel = 'w-river'; break;
    case 'fork': forkRiver(s); ui.page = 'fork'; ui.sel = 'w-river'; break;
    case 'fork-done': forkRiver(s); forkDone(s); ui.sel = 'w-river-copy'; ui.bars = [{ kind: 'fork_chosen', world: 'w-river', by: 'Ben', copy: 'w-river-copy' }]; break;
    case 'fork-copy': forkRiver(s); forkDone(s); ui.page = 'detail'; ui.sel = 'w-river-copy'; break;
    case 'fork-copy-confirm': forkRiver(s); forkDone(s); ui.page = 'detail'; ui.sel = 'w-river-copy'; ui.dialog = { kind: 'fork_switch', world: 'w-river-copy' }; break;
    case 'newgame': {
      s = baseState(); pick(s, ['w-new', 'w-sand', 'w-solo', 'w-road', 'w-river']);
      w(s, 'w-road').state = { kind: 'up_to_date' }; w(s, 'w-river').state = { kind: 'up_to_date' };
      const n: Notice = { id: 'n1', at: Z(13, 11, 18), kind: 'new_game_started', world: 'w-new', earlier_world: 'w-sand' }; s.notices = [n]; ui.sel = 'w-new'; break;
    }
    case 'deleted': s = baseState(); pick(s, ['w-sand', 'w-solo', 'w-gone', 'w-road']); w(s, 'w-road').state = { kind: 'up_to_date' }; ui.sel = 'w-gone'; break;
    case 'deleted-shared': {
      s = baseState(); pick(s, ['w-sand', 'w-solo', 'w-gone', 'w-road']); w(s, 'w-road').state = { kind: 'up_to_date' };
      const g = w(s, 'w-gone'); g.shared = true; g.crew = 'sunday-diggers';
      g.versions = [{ id: 'gone-3', at: Z(9, 20, 30), by: 'Anna', with: [], play_ticks: pt(9, 5), on_this_pc: false, in_crew: true, current: false }, ...g.versions.map((v) => ({ ...v, in_crew: true }))];
      ui.sel = 'w-gone'; break;
    }
    case 'deleted-remove': s = baseState(); pick(s, ['w-sand', 'w-solo', 'w-gone', 'w-road']); w(s, 'w-road').state = { kind: 'up_to_date' }; ui.sel = 'w-gone'; ui.dialog = { kind: 'remove_world', world: 'w-gone' }; break;
    case 'settings': ui.page = 'settings'; break;
    case 'report': ui.page = 'settings'; ui.report = { text: 'Ben hosted Flower Hill last night, but the world didn’t arrive on my PC. The row says “Arriving” and stays there.' }; break;
    case 'report-sent': ui.page = 'settings'; ui.report = { text: 'x', sent: true }; break;
    case 'crash': break; // the bridge has a crash record waiting (crash_question)
    case 'privacy': ui.page = 'settings'; ui.dialog = { kind: 'privacy', back: null }; break;
    case 'update-ready-dialog': ui.dialog = { kind: 'update_ready', version: '0.2.0' }; break;
    case 'nogame': s = firstStart(s); s.game.found = false; s.game.version = null; s.game.account_id = null; s.game.saves_folder = null; s.worlds = []; break;
    case 'nogame-settings': s.game.found = false; s.game.version = null; s.game.account_id = null; s.game.saves_folder = null; ui.page = 'settings'; break;
    // a second manager: the invite link was made on another PC, so this one has none to show
    case 'crew-manager2': s.crews[0].invite_link = null; ui.page = 'crew'; break;
    // the crew's storage cannot be reached (spec 10.2); needs `offline` from the backend
    case 'offline': s.crews[0].offline = true; w(s, 'w-sand').state = { kind: 'sending', fraction: 0.4 }; w(s, 'w-river').state = { kind: 'up_to_date' }; ui.sel = 'w-sand'; break;
    case 'detail-fork': forkRiver(s); ui.page = 'detail'; ui.sel = 'w-river'; break;
    // the newest save could not be sent (too large, storage full, another failure)
    case 'too-large': w(s, 'w-road').state = { kind: 'too_large', limit_mib: 200, needs_storage_update: false, updater: null }; w(s, 'w-river').state = { kind: 'up_to_date' }; ui.page = 'detail'; ui.sel = 'w-road'; break;
    case 'too-large-update': {
      s = asFinn(s); pick(s, ['w-sand', 'w-road', 'w-river']); crewReady(s); for (const x of s.worlds) x.state = { kind: 'up_to_date' };
      w(s, 'w-road').state = { kind: 'too_large', limit_mib: 20, needs_storage_update: true, updater: 'Paul' }; w(s, 'w-road').game_row = { ...w(s, 'w-road').game_row!, size: '24 MB' }; ui.page = 'detail'; ui.sel = 'w-road'; break;
    }
    case 'storage-full': w(s, 'w-road').state = { kind: 'storage_full', retry_at: Z(13, 11, 30) }; w(s, 'w-river').state = { kind: 'up_to_date' }; ui.page = 'detail'; ui.sel = 'w-road'; break;
    case 'send-failed': w(s, 'w-road').state = { kind: 'send_failed', problem: 'network', retry_at: Z(13, 11, 24) }; w(s, 'w-river').state = { kind: 'up_to_date' }; ui.page = 'detail'; ui.sel = 'w-road'; break;
    case 'send-failed-quota': w(s, 'w-road').state = { kind: 'send_failed', problem: 'quota', retry_at: Z(13, 11, 24) }; w(s, 'w-river').state = { kind: 'up_to_date' }; ui.page = 'detail'; ui.sel = 'w-road'; break;
    case 'not-sent': {
      w(s, 'w-sand').state = { kind: 'too_large', limit_mib: 20, needs_storage_update: true, updater: null }; w(s, 'w-sand').game_row = { ...w(s, 'w-sand').game_row!, size: '24 MB' };
      w(s, 'w-road').state = { kind: 'storage_full', retry_at: Z(13, 11, 30) };
      w(s, 'w-river').state = { kind: 'send_failed', problem: 'rejected', retry_at: Z(13, 11, 22) }; ui.sel = 'w-sand'; break;
    }
    case 'all': s = baseState(); break;
    default: break;
  }
  return { state: s, ui };
}

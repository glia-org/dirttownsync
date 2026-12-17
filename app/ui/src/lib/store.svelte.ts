// The window's state: what the backend pushed (`app`), plus what only the window knows (page, dialogs, bars).
import { api, inTauri, isActionError, listen, openExternal } from './api';
import { clock, i18n, systemLanguage, t } from './i18n.svelte';
import type { ActionError, AppState, CrashMode, CrashQuestion, CrewView, JoinPreview, Language, Notice, Progress, ReportInfo, ReportKind, SendError, Settings, UpdateMode, UpdateStatus, WorldView } from './types';
import { bySite, type WorldX } from './world';

export type Page = 'home' | 'detail' | 'crew' | 'create' | 'settings' | 'fork';
export type Dialog =
  | { kind: 'restore'; world: string; version: string }
  | { kind: 'unshare'; world: string }
  | { kind: 'remove_world'; world: string }
  | { kind: 'renew'; crew: string }
  | { kind: 'remove'; crew: string; device: string }
  | { kind: 'make_manager'; crew: string; device: string }
  | { kind: 'step_down'; crew: string }
  | { kind: 'takeover'; world: string }
  | { kind: 'fork_switch'; world: string }
  | { kind: 'leave'; crew: string }
  | { kind: 'join'; link: string; preview: JoinPreview }
  | { kind: 'update_ready'; version: string }
  // Reports.svelte draws these three
  | { kind: 'report' }
  | { kind: 'crash'; question: CrashQuestion }
  | { kind: 'privacy'; back: Dialog | null };

export const REPORT_DIALOGS = ['report', 'crash', 'privacy'];

/** Bars the window makes itself after an action (spec §10.3). */
export type Bar =
  | { id: string; kind: 'shared'; crew: string; world: string }
  | { id: string; kind: 'takenover'; world: string; from?: string }
  | { id: string; kind: 'restored'; world: string; date: string }
  | { id: string; kind: 'fork_chosen'; world: string; by: string; copy?: string }
  | { id: string; kind: 'fork_switched'; by: string }
  | { id: string; kind: 'removed_member'; name: string }
  | { id: string; kind: 'renewed'; crew: string }
  | { id: string; kind: 'manager'; name: string }
  | { id: string; kind: 'left'; crew: string }
  | { id: string; kind: 'stepped_down'; crew: string };

export interface Toast { title: string; body?: string; world?: string; error?: boolean }

export type StoreChoice = 'cf' | 'onedrive' | 'dropbox' | 'gdrive';
export const ui = $state({
  app: null as AppState | null,
  update: null as UpdateStatus | null,
  updateBarClosed: null as string | null,
  page: 'home' as Page,
  sel: null as string | null,
  rename: false,
  dialog: null as Dialog | null,
  toast: null as Toast | null,
  bars: [] as Bar[],
  crewSel: null as string | null,
  joined: null as { crew: string; total: number } | null,
  width: typeof window !== 'undefined' ? window.innerWidth : 1200,
  dark: false,
  dev: false,
  maximized: false,
  busy: false,
  pasteLink: '',
  joinError: '',
  reportInfo: null as ReportInfo | null,
  /** The report being written: kept for the session when the dialog is closed. */
  report: { kind: 'problem' as ReportKind, text: '', contact: '', include: true, diagnostics: '', busy: false, sent: '', error: '' },
  crashBusy: false,
  /** The IDs of a crash report just sent, shown in the question's dialog until it is closed. */
  crashSent: null as string[] | null,
  create: {
    step: 'where', store: 'cf' as StoreChoice, token: '', name: '', folder: '', busy: false, error: '', errorToken: false, failedStep: '',
    progressStep: '', progress: 0, link: '', share: {} as Record<string, boolean>, useFolder: false
  }
});

/** Whether the last input was the keyboard, so focus can follow a keyboard user without drawing a ring for a mouse click. */
export const kbd = { last: false };

let toastTimer: ReturnType<typeof setTimeout> | undefined;
let barId = 0;

/** Where friends get the app. There is no invite web page: they install the app, then paste the link in it. */
export const APP_SITE = 'glia-org.github.io/dirttownsync';
export function inviteHowTo(): string {
  return t('Paste it in your Discord or Steam chat. Friends who don’t have the app yet get it from {site} and then paste the link in the app. They need no account.', { site: APP_SITE });
}

// ------------------------------------------------------------------ derived values

export function lang(): Language { return ui.app?.settings.language ?? systemLanguage(); }
export function wclass(): 'w-wide' | 'w-mid' | 'w-narrow' {
  return ui.width >= 1000 ? 'w-wide' : ui.width >= 700 ? 'w-mid' : 'w-narrow';
}
export function noCrew(): boolean { return !ui.app || ui.app.crews.length === 0; }
export function useSplit(): boolean { return wclass() === 'w-wide' && !noCrew(); }
export function worlds(): WorldView[] { return ui.app?.worlds ?? []; }
export function world(id: string | null): WorldView | undefined { return id ? worlds().find((w) => w.world === id) : undefined; }
export function selected(): WorldView | undefined {
  const w = world(ui.sel);
  if (w) return w;
  const sorted = bySite(worlds());
  return sorted[0]?.worlds[0];
}
export function crew(): CrewView | undefined {
  const cs = ui.app?.crews ?? [];
  return cs.find((c) => c.crew === ui.crewSel) ?? cs[0];
}
export function crewOf(w: WorldView): CrewView | undefined { return ui.app?.crews.find((c) => c.crew === w.crew); }
export function me(): string { return ui.app?.me ?? ''; }
export function copyOf(w: WorldView): { world: string; head: string; by: string } | undefined { return (w as WorldX).copy_of; }

// ------------------------------------------------------------------ messages

export function toast(title: string, opts: Partial<Toast> = {}) {
  ui.toast = { title, ...opts };
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (ui.toast = null), opts.world ? 12000 : 6000);
}
export function closeToast() { ui.toast = null; }
type DistOmit<T, K extends keyof any> = T extends unknown ? Omit<T, K> : never;
export function addBar(b: DistOmit<Bar, 'id'>) { ui.bars = [{ ...b, id: 'b' + ++barId } as Bar, ...ui.bars]; }
export function closeBar(id: string) { ui.bars = ui.bars.filter((b) => b.id !== id); }

export function errorText(e: unknown, ctx: 'join' | 'token' | 'general' | 'send' = 'general'): string {
  if (!isActionError(e)) return t('Something went wrong. Try again.');
  const err = e as ActionError;
  switch (err.kind) {
    case 'game_running': return t('The game is running. Close it, then try again.');
    case 'not_allowed': return t('This isn’t possible right now.');
    case 'bad_link': return t('This isn’t a crew invite link. Copy the whole link and try again.');
    case 'store': {
      const d = err.detail;
      if (ctx === 'token') return d === 'Network' ? t('No connection to Cloudflare. Check your internet connection and try again.') : t('Setting up didn’t finish. Nothing is lost; try again.');
      if (ctx === 'join') {
        if (d === 'Unauthorized' || d === 'LinkRenewed' || d === 'NotFound') return t('This invite link no longer works. Ask for a new one.');
        if (d === 'Network') return t('Can’t join right now: no connection to the crew’s storage. Try again later.');
        // this PC's ID is in the crew under another key: the storage's only refusal of a join
        if (d === 'Rejected') return t('This PC is already in the crew, but its key is missing here. Ask a manager to remove this PC from the crew, then open the link again.');
      }
      if (d === 'Network') return t('Can’t reach the crew’s storage.');
      if (d === 'StorageFull') return ctx === 'send' ? t('The crew’s storage is full. The app tries again on its own.') : t('The crew’s storage is full.');
      if (d === 'Quota') return ctx === 'send' ? t('The crew’s storage has reached its daily limit. Your save is sent once the limit resets, tomorrow.') : t('The crew’s storage has reached its daily limit. Try again tomorrow.');
      return t('Something went wrong. Try again.');
    }
    case 'other': {
      const d = typeof err.detail === 'string' ? err.detail : '';
      if (d === 'cloudflare_bad_token') return t('Cloudflare didn’t accept this token. Copy it again from the token page.');
      if (d.startsWith('cloudflare_missing_permission:')) return t('This token can’t set up storage. Create it again from the token page in this app.');
      if (d === 'device_taken') return t('This PC is already in the crew, but its key is missing here. Ask a manager to remove this PC from the crew, then open the link again.');
      if (d === 'cloudflare_not_answering') return t('The crew’s storage doesn’t answer yet. Try again in a few minutes.');
      if (d.startsWith('cloudflare_api:')) return t('Cloudflare refused: {detail}', { detail: d.slice('cloudflare_api:'.length) });
      return t('Something went wrong. Try again.');
    }
  }
}

/** A setup error that a second try with the same token cannot fix. */
export function isTokenError(e: unknown): boolean {
  const d = isActionError(e) && e.kind === 'other' && typeof e.detail === 'string' ? e.detail : '';
  return d === 'cloudflare_bad_token' || d.startsWith('cloudflare_missing_permission:');
}

/** Runs a backend call; a failure becomes a message. Returns whether it worked. */
export async function attempt<T>(fn: () => Promise<T>, ctx: 'join' | 'token' | 'general' | 'send' = 'general', handled?: (e: unknown) => boolean): Promise<{ ok: true; value: T } | { ok: false }> {
  try { return { ok: true, value: await fn() }; } catch (e) {
    if (!(isAlreadyMember(e) && handled?.(e))) toast(errorText(e, ctx), { error: true });
    return { ok: false };
  }
}
/** The backend says this when the invite is for a crew this PC is already in. */
function isAlreadyMember(e: unknown): boolean { return isActionError(e) && e.kind === 'other' && e.detail === 'already in this crew'; }

// ------------------------------------------------------------------ state from the backend

export function applyState(s: AppState) {
  ui.app = s;
  i18n.lang = s.settings.language ?? systemLanguage();
  if (typeof document !== 'undefined') document.documentElement.lang = i18n.lang;
}

export async function init(patch?: Record<string, any>) {
  clock.t++;
  setInterval(() => clock.t++, 30000);
  const mq = typeof matchMedia !== 'undefined' ? matchMedia('(prefers-color-scheme: dark)') : null;
  ui.dark = !!mq?.matches;
  mq?.addEventListener('change', (e) => (ui.dark = e.matches));
  window.addEventListener('resize', () => (ui.width = window.innerWidth));
  window.addEventListener('keydown', () => (kbd.last = true), true);
  window.addEventListener('pointerdown', () => (kbd.last = false), true);
  ui.dev = await api.devBuild().catch(() => false);
  applyState(await api.getState());
  await listen<AppState>('state', applyState);
  ui.update = await api.getUpdateStatus().catch(() => null);
  await listen<UpdateStatus>('update', (u) => (ui.update = u));
  // the player clicked the "update ready" notification
  await listen<string>('update-clicked', (version) => { ui.dialog = { kind: 'update_ready', version }; });
  await listen<Notice>('notice', () => { /* notices arrive inside the state */ });
  ui.reportInfo = await api.reportInfo().catch(() => null);
  await listen<null>('open-report', () => { void openReport(); });
  // A crash record from an earlier run, and the setting says ask.
  const crash = await api.crashQuestion().catch(() => null);
  if (crash && !ui.dialog) ui.dialog = { kind: 'crash', question: crash };
  await listen<Progress>('progress', (p) => {
    if (p.op !== 'create_crew') return;
    ui.create.progressStep = p.step;
    ui.create.progress = p.fraction;
  });
  if (inTauri) {
    await listen<string[]>('deep-link', (urls) => { if (urls[0]) void startJoin(urls[0]); });
    try {
      const { getCurrent } = await import('@tauri-apps/plugin-deep-link');
      const cur = await getCurrent();
      if (cur?.[0]) void startJoin(cur[0]);
    } catch { /* no deep link on this start */ }
  }
  if (patch) applyPatch(patch);
}

/** Browser preview: ?show=<screen> opens that screen. */
export function applyPatch(p: Record<string, any>) {
  if (p.page) ui.page = p.page;
  if (p.sel) ui.sel = p.sel;
  if (p.rename) ui.rename = true;
  if (p.dialog) ui.dialog = p.dialog;
  if (p.step) { ui.create.step = p.step; ui.page = 'create'; }
  if (p.progress != null) { ui.create.progress = p.progress; ui.create.progressStep = 'starting'; }
  if (p.bars) for (const b of [...p.bars].reverse()) addBar(b);
  if (p.joined) ui.joined = p.joined;
  if (p.report) {
    ui.report.text = p.report.text;
    void openReport().then(() => { if (p.report.sent) ui.report.sent = 'k7q2m9xa'; });
  }
}

// ------------------------------------------------------------------ navigation

export function go(page: Page) { ui.page = page; ui.dialog = null; ui.rename = false; ui.toast = null; }
export function selectWorld(id: string) {
  ui.toast = null; ui.sel = id; ui.rename = false;
  ui.page = useSplit() ? 'home' : 'detail';
}
export function back() {
  if (ui.dialog?.kind === 'update_ready' && !ui.update?.waiting) laterUpdate();
  else if (ui.dialog?.kind === 'privacy' && ui.dialog.back) ui.dialog = ui.dialog.back;
  else if (ui.dialog?.kind === 'report' && ui.report.busy) return;
  else if (ui.dialog?.kind === 'crash' && ui.crashSent) { ui.dialog = null; ui.crashSent = null; }
  else if (ui.dialog) ui.dialog = null;
  else if (ui.rename) ui.rename = false;
  else if (ui.toast) ui.toast = null;
  else if (ui.page === 'detail' || ui.page === 'fork') ui.page = 'home';
  else if (ui.page === 'create') ui.page = noCrew() ? 'home' : 'crew';
  else if (ui.page !== 'home') ui.page = 'home';
}

// ------------------------------------------------------------------ actions

export async function rename(id: string, name: string) {
  const n = name.trim();
  if (n && n.length <= 60) await attempt(() => api.renameWorld(id, n));
  ui.rename = false;
}

/** Sends a save that could not be sent again at once. */
export async function sendNow(id: string) { await attempt(() => api.sendNow(id), 'send'); }
/** Saves above this size need the crew's storage updated (shown in the texts about a failed update). */
const OLD_LIMIT_MB = 20;
/** Why the creator's PC could not update the crew's storage: one plain text for the bar and the toast, no provider text. */
export function storageProblem(e: ActionError): string {
  const d = e.kind === 'other' && typeof e.detail === 'string' ? e.detail : '';
  if (isStorageAccessLost(e)) return t('The access saved in this app can’t update the crew’s storage. Saves over {limit} MB can’t be shared until it can, and trying again every hour won’t change that.', { limit: OLD_LIMIT_MB });
  const retry = t('The app tries again every hour.');
  if (e.kind === 'store' && e.detail === 'Network') return t('No connection to Cloudflare.') + ' ' + retry;
  if (d === 'cloudflare_not_answering') return t('The crew’s storage doesn’t answer yet.') + ' ' + retry;
  if (d.startsWith('cloudflare_api:')) return t('Cloudflare turned the update down.') + ' ' + retry;
  return t('Something went wrong.') + ' ' + retry;
}
/** The saved access was revoked or lacks a permission: retrying cannot help. */
export function isStorageAccessLost(e: ActionError): boolean {
  const d = e.kind === 'other' && typeof e.detail === 'string' ? e.detail : '';
  return d === 'cloudflare_bad_token' || d.startsWith('cloudflare_missing_permission:');
}
/** Try now for a failed storage update. Returns whether it worked; a failure is a toast with the same text as the bar. */
export async function retryStorageUpdate(crew: string): Promise<boolean> {
  try { await api.retryStorageUpdate(crew); return true; } catch (e) {
    toast(isActionError(e) ? storageProblem(e as ActionError) : t('Something went wrong. Try again.'), { error: true });
    return false;
  }
}

export async function share(id: string, crewId?: string) {
  const c = ui.app!.crews.find((x) => x.crew === crewId) ?? ui.app!.crews[0];
  if (!c) return;
  const r = await attempt(() => api.shareWorld(id, c.crew));
  if (r.ok) addBar({ kind: 'shared', crew: c.name, world: id });
}

export function askDialog(d: Dialog) { ui.dialog = d; }

/** "Later" in the update dialog: Settings, with the Updates section in view and its restart button focused. */
export function laterUpdate() {
  ui.dialog = null;
  ui.page = 'settings';
  // after the page has rendered and the dialog has given the focus back
  setTimeout(() => {
    const el = document.getElementById('update-restart') ?? document.getElementById('updates');
    el?.scrollIntoView({ block: 'center' });
    el?.focus({ preventScroll: true });
  }, 60);
}

export async function confirmDialog() {
  const d = ui.dialog;
  if (!d) return;
  if (d.kind === 'update_ready') {
    // the dialog stays open while the restart waits for the game or a transfer
    await restartNow();
    if (!ui.update?.waiting && ui.dialog === d) ui.dialog = null;
    return;
  }
  ui.dialog = null;
  const app = ui.app!;
  switch (d.kind) {
    case 'unshare': { const r = await attempt(() => api.stopSharing(d.world)); if (r.ok) ui.bars = ui.bars.filter((b) => !(b.kind === 'shared' && b.world === d.world)); break; }
    case 'remove_world': { const r = await attempt(() => api.removeWorld(d.world)); if (r.ok) ui.page = 'home'; break; }
    case 'restore': {
      const before = new Set(app.worlds.map((w) => w.world));
      const w = world(d.world); const v = w?.versions.find((x) => x.id === d.version);
      const r = await attempt(() => api.restoreVersion(d.world, d.version));
      if (r.ok) {
        const now = await api.getState(); applyState(now);
        const nw = now.worlds.find((x) => !before.has(x.world));
        if (nw) { addBar({ kind: 'restored', world: nw.world, date: v?.at ?? '' }); ui.sel = nw.world; ui.page = useSplit() ? 'home' : 'detail'; }
      }
      break;
    }
    case 'renew': { const r = await attempt(() => api.renewInvite(d.crew)); if (r.ok) addBar({ kind: 'renewed', crew: d.crew }); break; }
    case 'remove': {
      const c = ui.app!.crews.find((x) => x.crew === d.crew); const m = c?.members.find((x) => x.device === d.device);
      const r = await attempt(() => api.removeMember(d.crew, d.device)); if (r.ok && m) addBar({ kind: 'removed_member', name: m.name }); break;
    }
    case 'make_manager': {
      const c = ui.app!.crews.find((x) => x.crew === d.crew); const m = c?.members.find((x) => x.device === d.device);
      const r = await attempt(() => api.makeManager(d.crew, d.device)); if (r.ok && m) addBar({ kind: 'manager', name: m.name }); break;
    }
    case 'step_down': {
      const name = app.crews.find((x) => x.crew === d.crew)?.name ?? '';
      const r = await attempt(() => api.stepDown(d.crew)); if (r.ok) addBar({ kind: 'stepped_down', crew: name }); break;
    }
    case 'takeover': {
      const w = world(d.world); const from = w?.state.kind === 'stopped_responding' ? w.state.name : undefined;
      const r = await attempt(() => api.takeOver(d.world)); if (r.ok) { addBar({ kind: 'takenover', world: d.world, from }); ui.sel = d.world; }
      break;
    }
    case 'fork_switch': {
      const w = world(d.world); const c = w && copyOf(w);
      if (w && c) {
        const r = await attempt(() => api.chooseVersion(c.world, c.head));
        if (r.ok) { addBar({ kind: 'fork_switched', by: c.by }); ui.page = 'home'; ui.sel = c.world; }
      }
      break;
    }
    case 'leave': {
      const name = app.crews.find((x) => x.crew === d.crew)?.name ?? '';
      const r = await attempt(() => api.leaveCrew(d.crew)); if (r.ok) { ui.page = 'home'; ui.crewSel = null; addBar({ kind: 'left', crew: name }); }
      break;
    }
    case 'join': {
      const known = app.crews.find((x) => x.name === d.preview.crew_name);
      const r = await attempt(() => api.joinCrew(d.link), 'join', () => {
        // Joined before: the crew is already here, so show it instead of an error.
        if (!known) return false;
        ui.pasteLink = ''; ui.joinError = ''; ui.crewSel = known.crew; ui.page = 'crew';
        toast(t('You’re already in {crew}.', { crew: known.name }));
        return true;
      });
      if (r.ok) {
        ui.pasteLink = ''; ui.joinError = ''; ui.page = 'home';
        const s = await api.getState(); applyState(s);
        const c = s.crews.find((x) => x.name === d.preview.crew_name);
        ui.joined = { crew: c?.crew ?? '', total: d.preview.worlds };
      }
      break;
    }
  }
}

export async function chooseHead(worldId: string, head: string) {
  const w = world(worldId); if (!w) return;
  const before = new Set(worlds().map((x) => x.world));
  const by = w.fork?.heads.find((h) => h.id === head)?.by ?? '';
  const r = await attempt(() => api.chooseVersion(worldId, head));
  if (!r.ok) return;
  const s = await api.getState(); applyState(s);
  const copy = s.worlds.find((x) => !before.has(x.world));
  addBar({ kind: 'fork_chosen', world: worldId, by, copy: copy?.world });
  ui.page = 'home'; ui.sel = copy?.world ?? worldId;
}

export async function startJoin(link: string) {
  const l = link.trim();
  ui.joinError = '';
  if (!l) { ui.joinError = t('Paste the invite link first.'); return; }
  const r = await attempt(() => api.previewJoin(l), 'join').catch(() => ({ ok: false as const }));
  if (r.ok) ui.dialog = { kind: 'join', link: l, preview: r.value };
  else if (ui.page === 'settings' || (noCrew() && (ui.page === 'home' || ui.page === 'crew'))) {
    // The page has the paste field: the error stands under it. Anywhere else (a link opened from outside) the notice stays.
    ui.joinError = ui.toast?.title ?? '';
    ui.toast = null;
  }
}

export async function setSetting(patch: Partial<Settings>) {
  if (!ui.app) return;
  await attempt(() => api.setSettings({ ...ui.app!.settings, ...patch }));
}

export async function setUpdateMode(mode: UpdateMode) {
  const r = await attempt(() => api.setUpdateMode(mode));
  if (r.ok) ui.update = r.value;
}
export async function checkUpdatesNow() {
  if (ui.update) ui.update = { ...ui.update, checking: true, outcome: null };
  const r = await attempt(() => api.checkUpdatesNow());
  if (r.ok) ui.update = r.value;
}
export async function restartNow() {
  const r = await attempt(() => api.restartNow());
  if (r.ok) ui.update = r.value;
}

export async function copyInvite(link: string | null) {
  if (!link) return;
  try { await navigator.clipboard.writeText(link); } catch { /* clipboard may be refused outside the app */ }
  toast(t('Invite link copied. Paste it in your Discord or Steam chat.'));
}

export async function openSteam(kind: 'game' | 'workshop', item?: number | null) {
  const url = kind === 'workshop' && item ? `steam://url/CommunityFilePage/${item}` : 'steam://nav/games/details/5275590';
  toast(kind === 'workshop' ? t('Opening the Workshop page in Steam…') : t('Opening Dirt Town in your Steam library…'));
  try { await openExternal(url); } catch { /* Steam not installed */ }
}
export async function openWeb(url: string) {
  try { await openExternal(url); } catch { /* no browser */ }
  toast(t('The page opened in your browser.'));
}

export async function createCloudflare() {
  const c = ui.create;
  c.busy = true; c.error = ''; c.errorToken = false; c.progress = 0; c.progressStep = ''; c.step = 'cf-setup';
  try {
    c.link = await api.createCrewCloudflare(c.name.trim(), c.token.trim());
    c.step = 'done';
  } catch (e) { c.error = errorText(e, 'token'); c.errorToken = isTokenError(e); }
  c.busy = false;
}
export async function createFolder() {
  const c = ui.create;
  c.busy = true; c.error = '';
  try { c.link = await api.createCrewFolder(c.name.trim(), c.folder.trim()); c.step = 'done'; } catch (e) { c.error = errorText(e); }
  c.busy = false;
}
export function startCreate() {
  Object.assign(ui.create, { step: 'where', store: 'cf', token: '', name: '', folder: '', busy: false, error: '', errorToken: false, progressStep: '', progress: 0, link: '', share: {}, useFolder: false });
  ui.page = 'create';
}
export async function finishCreate() {
  const c = ui.create;
  const s = ui.app!;
  const nc = s.crews[s.crews.length - 1];
  if (nc) {
    ui.crewSel = nc.crew;
    for (const [id, on] of Object.entries(c.share)) if (on) void api.shareWorld(id, nc.crew);
  }
  ui.page = 'crew';
}

// ------------------------------------------------------------------ reports

/** "Report a problem or idea…": a sent report starts a new one; one that wasn't sent keeps its text. */
export async function openReport() {
  const r = ui.report;
  if (r.sent) Object.assign(r, { kind: 'problem', text: '', contact: '', include: true, sent: '' });
  r.error = '';
  ui.dialog = { kind: 'report' };
  r.diagnostics = await api.reportDiagnostics().catch(() => '');
}

export function openPrivacy() {
  const d = ui.dialog;
  ui.dialog = { kind: 'privacy', back: d && d.kind !== 'privacy' ? d : null };
}

export function sendErrorText(e: unknown): string {
  const err = (typeof e === 'object' && e !== null && 'kind' in e ? e : { kind: 'no_connection' }) as SendError;
  switch (err.kind) {
    case 'not_set_up': return t('Reporting isn’t set up in this build. Copy the report and send it to whoever gave you Dirt Town Sync.');
    case 'no_answer': return t('The report service didn’t answer in time. Try again in a few minutes.');
    case 'busy': return t('The report service is busy right now (answer {s}). Try again in a few minutes.', { s: err.status });
    case 'refused': return t('The report service didn’t accept the report (answer {s}).', { s: err.status });
    default: return t('Couldn’t reach the report service. Check your internet connection and try again.');
  }
}

export async function sendReport() {
  const r = ui.report;
  if (!r.text.trim() || r.busy) return;
  r.busy = true; r.error = '';
  try {
    r.sent = await api.sendReport(r.kind, r.text.trim(), r.contact.trim(), r.include ? r.diagnostics : null);
  } catch (e) { r.error = sendErrorText(e); }
  r.busy = false;
}

/** The diagnostics on the clipboard, for a build that can't send or a report that didn't go. */
export async function copyDiagnostics() {
  const text = ui.report.diagnostics || (await api.reportDiagnostics().catch(() => ''));
  try { await navigator.clipboard.writeText(text); } catch { /* clipboard may be refused outside the app */ }
  toast(t('Diagnostics copied. Paste them into your message.'));
}

/** Report, contact and diagnostics on the clipboard, for a build that can't send or a report that didn't go. */
export async function copyReport() {
  const r = ui.report;
  const diag = r.include ? (r.diagnostics || (await api.reportDiagnostics().catch(() => ''))) : '';
  const text = [r.kind === 'problem' ? 'Problem' : 'Idea', r.text.trim(), r.contact.trim() && `Contact: ${r.contact.trim()}`, diag].filter(Boolean).join('\n\n');
  try { await navigator.clipboard.writeText(text); } catch { /* clipboard may be refused outside the app */ }
  toast(t('Report copied. Paste it into your message.'));
}

export async function answerCrash(send: boolean) {
  if (ui.crashBusy) return;
  ui.crashBusy = true;
  try {
    const sent = await api.answerCrash(send);
    if (send && sent.length) ui.crashSent = sent;
    else { ui.dialog = null; if (send) toast(t('Crash report sent. Thank you.')); }
  } catch (e) {
    ui.dialog = null;
    toast(t('The crash report wasn’t sent: {why} It stays on this PC, and the app asks again at the next start.', { why: sendErrorText(e) }), { error: true });
  }
  ui.crashBusy = false;
}

export async function setCrashMode(mode: CrashMode) {
  const r = await attempt(() => api.setCrashMode(mode));
  if (r.ok) ui.reportInfo = r.value;
}

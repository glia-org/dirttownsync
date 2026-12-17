// Dates, durations, sizes and names, formatted on the UI side from the backend's values (spec §10.12).
import { clock, i18n, joinNames, t } from './i18n.svelte';
import type { AppState, CrewView, GameRow, Played, WorldView, StoreKind } from './types';

const NB = ' ';
const DAYS_EN = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const DAYS_DE = ['So', 'Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa'];
const MON_EN = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const MON_DE = ['Jan.', 'Feb.', 'März', 'Apr.', 'Mai', 'Juni', 'Juli', 'Aug.', 'Sept.', 'Okt.', 'Nov.', 'Dez.'];

/** "Now" for relative times. The browser preview pins it to the look study's Sun 13 Dec 2026, 11:20. */
let fixedNow: number | null = null;
export function pinNow(ms: number | null) { fixedNow = ms; }
export function now(): number { void clock.t; return fixedNow ?? Date.now(); }

const p2 = (n: number) => String(n).padStart(2, '0');
const dayKey = (d: Date) => d.getFullYear() * 400 + d.getMonth() * 32 + d.getDate();
function dayDiff(a: Date, b: Date): number {
  return Math.round((Date.UTC(a.getFullYear(), a.getMonth(), a.getDate()) - Date.UTC(b.getFullYear(), b.getMonth(), b.getDate())) / 86400000);
}

/** "Sat 12 Dec" / "Sa, 12. Dez." */
export function fmtDay(iso: string): string {
  const d = new Date(iso);
  if (i18n.lang === 'de') return `${DAYS_DE[d.getDay()]},${NB}${d.getDate()}.${NB}${MON_DE[d.getMonth()]}`;
  return `${DAYS_EN[d.getDay()]}${NB}${d.getDate()}${NB}${MON_EN[d.getMonth()]}`;
}
/** "12 Dec" / "12. Dez." (no weekday) */
export function fmtShortDay(iso: string): string {
  const d = new Date(iso);
  if (i18n.lang === 'de') return `${d.getDate()}.${NB}${MON_DE[d.getMonth()]}`;
  return `${d.getDate()}${NB}${MON_EN[d.getMonth()]}`;
}
export function fmtTime(iso: string): string { const d = new Date(iso); return `${p2(d.getHours())}:${p2(d.getMinutes())}`; }
/** "Today, 11:18" / "Sat 12 Dec, 21:40" */
export function fmtWhen(iso: string): string {
  const d = new Date(iso);
  if (dayDiff(new Date(now()), d) === 0) return `${i18n.lang === 'de' ? 'Heute' : 'Today'}, ${fmtTime(iso)}`;
  return `${fmtDay(iso)}, ${fmtTime(iso)}`;
}
/** "11 h ago", "yesterday", "3 days ago" */
export function fmtAgo(iso: string): string {
  const ms = now() - new Date(iso).getTime();
  const min = Math.floor(ms / 60000);
  if (min < 1) return t('just now');
  if (min < 60) return t('{m} min ago', { m: min });
  const dd = dayDiff(new Date(now()), new Date(iso));
  if (dd <= 0) return t('{h} h ago', { h: Math.floor(min / 60) });
  return dd === 1 ? t('yesterday') : t('{d} days ago', { d: dd });
}
/** Play time text: "1 h 22 min", "10 h 04 min", "6 min" (spec §2). */
export function fmtMinutes(totalMin: number): string {
  const m = Math.max(0, Math.floor(totalMin));
  const h = Math.floor(m / 60);
  return h >= 1 ? `${h}${NB}h${NB}${p2(m % 60)}${NB}min` : `${m}${NB}min`;
}
export function fmtPlay(ticks: number): string { return fmtMinutes(ticks / 60 / 60); }
/** Minutes since an RFC 3339 time, as a duration text. */
export function fmtSince(iso: string): string { return fmtMinutes((now() - new Date(iso).getTime()) / 60000); }
export function minutesFrom(iso: string): number { return Math.max(0, Math.round((now() - new Date(iso).getTime()) / 60000)); }
export function minutesUntil(iso: string): number { return Math.max(0, Math.round((new Date(iso).getTime() - now()) / 60000)); }
export function fmtPercent(f: number): number { return Math.round(Math.max(0, Math.min(1, f)) * 100); }

/** Size for "Where the worlds are stored": "41 MB" (decimal comma in German). */
export function fmtMB(bytes: number): string {
  const mb = bytes / 1_000_000;
  const s = mb < 10 ? mb.toFixed(1) : Math.round(mb).toString();
  return (i18n.lang === 'de' ? s.replace('.', ',') : s) + NB + 'MB';
}

/** Size of the crew's storage: "350 MB", "1 GB", "1,2 GB" (decimal comma in German). */
export function fmtSize(bytes: number): string {
  if (bytes < 1_000_000_000) return fmtMB(bytes);
  const s = (Math.round(bytes / 100_000_000) / 10).toString();
  return (i18n.lang === 'de' ? s.replace('.', ',') : s) + NB + 'GB';
}

// ------------------------------------------------------------------ people

/** "You, with Anna and Ben" / "Anna hosted, with you" / "Du, mit Anna und Ben". */
export function whoText(p: Played | null, me: string, withNames = true, showHost = true): string {
  if (!p) return '';
  const de = i18n.lang === 'de';
  const isMe = (n: string) => n === me;
  const by = isMe(p.by) ? (de ? 'Du' : 'You') : p.by;
  const others = withNames ? p.with.map((n) => (isMe(n) ? (de ? 'dir' : 'you') : n)) : [];
  const host = p.hosted && showHost ? (de ? ' hat gehostet' : ' hosted') : '';
  const w = others.length ? (de ? ', mit ' : ', with ') + joinNames(others) : '';
  return by + host + w;
}
export function versionWho(v: { by: string | null; with: string[] }, me: string, hosted = false): string {
  return whoText({ at: '', by: v.by ?? '', with: v.with, hosted }, me);
}
/** Whether this save was made by the PC that hosted: versions don't carry it, the last play of the world does. */
export function versionHosted(v: { at: string; by: string | null }, last: Played | null): boolean {
  return !!last && last.hosted && last.at === v.at && last.by === v.by;
}

export function names(list: string[]): string { return joinNames(list); }

// ------------------------------------------------------------------ the game's own words (spec §4.7)

export function gameWords(s: AppState | null) {
  const de = (s?.game.language ?? 'de') === 'de';
  return de ? { load: 'Laden', nw: 'Neu', cont: 'Fortsetzen', host: 'Spiel hosten' } : { load: 'Load', nw: 'New', cont: 'Continue', host: 'Host game' };
}
export function gameRowParts(w: WorldView): string[] {
  const r: GameRow | null = w.game_row;
  return r ? [r.saved, r.size, r.play] : [];
}
export function gameRowText(w: WorldView): string { return gameRowParts(w).join(' · '); }

// ------------------------------------------------------------------ crew storage names

export function crewStorage(c: CrewView, owner: string): string {
  const kinds: Partial<Record<StoreKind, [string, string]>> = {
    cloudflare: ['{n}’s Cloudflare account', 'the crew’s Cloudflare account'], one_drive: ['{n}’s OneDrive', 'the crew’s OneDrive'],
    dropbox: ['{n}’s Dropbox', 'the crew’s Dropbox'], google_drive: ['{n}’s Google Drive', 'the crew’s Google Drive']
  };
  const k = kinds[c.kind];
  return k ? (owner ? t(k[0], { n: owner }) : t(k[1])) : t('a folder');
}
/** Who set the crew up, when the backend says. The managers change over time, so no manager is taken for the owner. */
export function creatorName(c: CrewView): string {
  return c.created_by ?? '';
}

export function worldTitle(w: WorldView): string { return w.name; }

export function pcLabel(platform: string): string {
  return platform === 'deck' ? t('Steam Deck') : platform === 'linux' ? t('Linux PC') : t('Windows PC');
}

export function dayNumber(iso: string): number { return dayKey(new Date(iso)); }

/** The game's row for a save made just now, in the game's words (restore dialog). */
export function gameJustNowRow(app: AppState, w: WorldView, ticks: number): string {
  const de = (app.game.language ?? 'de') === 'de';
  const mb = w.size / 1_000_000;
  return [de ? 'GERADE EBEN' : 'JUST NOW', mb < 1 ? '< 1 MB' : `${Math.round(mb)} MB`, fmtPlay(ticks)].join(' · ');
}

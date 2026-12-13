// What a world row or the details say about a world, derived from the backend's values.
import { fmtAgo, fmtPercent, fmtPlay, fmtSince, gameRowText, gameWords, minutesFrom, whoText } from './format';
import { t } from './i18n.svelte';
import type { AppState, WorldView } from './types';

export type ChipKind = 'ok' | 'sync' | 'wait' | 'play' | 'local' | 'fork' | 'you' | 'stale' | 'gone';
export interface Chip { k: ChipKind; icon: string; text: string; p?: number; detail?: string; live?: boolean; arriving?: boolean }
export type WorldX = WorldView & { copy_of?: { world: string; head: string; by: string } };

export function newest(w: WorldView): number {
  const at = w.last_played?.at ?? w.versions[0]?.at;
  return at ? new Date(at).getTime() : 0;
}

/** Sites in order of their newest save; inside a site, newest first (spec §10.2). */
export function bySite(worlds: WorldView[]): { site: string; title: string; worlds: WorldView[] }[] {
  const sites: { site: string; title: string; worlds: WorldView[] }[] = [];
  for (const w of [...worlds].sort((a, b) => newest(b) - newest(a))) {
    let s = sites.find((x) => x.site === w.site);
    if (!s) sites.push((s = { site: w.site, title: w.site_title, worlds: [] }));
    s.worlds.push(w);
  }
  return sites;
}

export function isCopy(w: WorldView): boolean { return !!(w as WorldX).copy_of; }

/** The short stamp, with detail text kept apart (amendments: stamps). */
export function chipOf(w: WorldView, offline = false): Chip {
  const s = w.state;
  const copy = (w as WorldX).copy_of;
  if (copy && s.kind === 'up_to_date') return { k: 'ok', icon: 'check', text: t('Kept as a copy') };
  switch (s.kind) {
    case 'up_to_date': return { k: 'ok', icon: 'check', text: t('Up to date') };
    case 'only_here': return { k: 'local', icon: 'pc', text: t('Only on this PC') };
    case 'sending':
      if (offline) return { k: 'wait', icon: 'pcoff', text: t('Waiting for the connection') };
      return { k: 'sync', icon: 'up', text: t('Sending'), p: fmtPercent(s.fraction), detail: t('Sending your save · {p} %', { p: fmtPercent(s.fraction) }) };
    case 'receiving':
      if (s.fraction <= 0) return { k: 'sync', icon: 'down', text: t('Arriving'), detail: t('Waiting to receive') };
      return { k: 'sync', icon: 'down', text: t('Arriving'), p: fmtPercent(s.fraction), arriving: true, detail: t('Receiving {n}’s save · {p} %', { n: s.from, p: fmtPercent(s.fraction) }) };
    case 'waiting_for_game':
      return { k: 'wait', icon: 'clock', text: t('Waiting'), detail: t('New save from {n} · arrives when the game closes', { n: s.from }) };
    case 'cant_place':
      return { k: 'wait', icon: 'clock', text: t('Waiting'), detail: s.needs_update ? t('Newer save waits for a game update') : t('Newer save can’t be added to the game yet') };
    case 'you_are_playing': return { k: 'you', icon: 'pad', text: t('You’re playing') };
    case 'playing': return { k: 'play', icon: 'pad', text: t('In use'), live: true, detail: t('{n} is playing', { n: s.name }) };
    case 'stopped_responding': return { k: 'stale', icon: 'pcoff', text: t('Stopped responding'), detail: t('{n}’s PC stopped responding', { n: s.name }) };
    case 'deleted_in_game':
      return { k: 'gone', icon: 'trash', text: t('Deleted in game'), detail: w.shared ? t('Comes back with the crew’s next save') : t('Earlier versions can still be played') };
    case 'two_versions': return { k: 'fork', icon: 'fork', text: t('Two versions'), detail: t('Two versions · choose one') };
  }
}

export function needsAttention(w: WorldView): boolean {
  return w.state.kind === 'playing' || w.state.kind === 'stopped_responding' || w.state.kind === 'two_versions';
}

export function metaText(w: WorldView, me: string): string {
  const lp = w.last_played;
  const at = lp?.at ?? w.versions[0]?.at;
  const when = at ? fmtAgo(at) : '';
  const s = w.state;
  const play = w.play_ticks ? fmtPlay(w.play_ticks) : '';
  if (s.kind === 'playing') return [t('Playing now: {who}', { who: whoText(lp, me, true, false) }), t('last save arrived {t}', { t: when })].join(' · ');
  if (s.kind === 'stopped_responding') return [t('{n}’s last save arrived {t}', { n: s.name, t: when }), play].filter(Boolean).join(' · ');
  return [t('Last played {t}', { t: when }), whoText(lp, me), play].filter(Boolean).join(' · ');
}

export function hintLine(w: WorldView, app: AppState): string {
  return `${t('In the game:')} ${w.site_title} → ${gameWords(app).load} → ${gameRowText(w)}`;
}

export function playingWorlds(ws: WorldView[]): WorldView[] { return ws.filter((w) => w.state.kind === 'playing'); }
export function staleWorlds(ws: WorldView[]): WorldView[] { return ws.filter((w) => w.state.kind === 'stopped_responding'); }
export function forkWorlds(ws: WorldView[]): WorldView[] { return ws.filter((w) => w.state.kind === 'two_versions'); }

export function sinceText(iso: string): string { return fmtSince(iso); }
export function minutesSilent(iso: string): number { return minutesFrom(iso); }

/** The world's name without its site ("sand pit with Anna"), for sentences. */
export function shortName(w: WorldView | undefined): string {
  if (!w) return '';
  const n = w.name;
  for (const sep of [' – ', ' · ']) if (n.startsWith(w.site_title + sep)) return n.slice(w.site_title.length + sep.length);
  return n;
}
export function capFirst(s: string): string { return s ? s[0].toUpperCase() + s.slice(1) : s; }

<script lang="ts">
  import { api } from '../lib/api';
  import { fmtDay, fmtMinutes, fmtSince, gameRowText, gameWords, minutesFrom, minutesUntil, names } from '../lib/format';
  import { t } from '../lib/i18n.svelte';
  import { addBar, askDialog, closeBar, crew, go, restartNow, selectWorld, ui, useSplit, world, worlds } from '../lib/store.svelte';
  import { forkWorlds, playingWorlds, shortName, staleWorlds } from '../lib/world';
  import type { Notice, WorldView } from '../lib/types';
  import Icon from './Icon.svelte';

  let { showWorldInStale = true, localOnly = false }: { showWorldInStale?: boolean; localOnly?: boolean } = $props();
  const app = $derived(ui.app!);
  const load = $derived(gameWords(app).load);
  const joinedCrew = $derived(ui.joined ? app.crews.find((c) => c.crew === ui.joined!.crew) : undefined);
  const joinedWorlds = $derived(worlds().filter((w) => w.crew === ui.joined?.crew));
  const receiving = $derived(joinedWorlds.filter((w) => w.state.kind === 'receiving').length);
  /** Still on its way: some world is arriving, or the crew's worlds are not listed yet. */
  const gettingWorlds = $derived(!!ui.joined && ui.joined.total > 0 && (receiving > 0 || joinedWorlds.length === 0));
  const offline = $derived(app.crews.some((c) => c.offline));
  const joinedSites = $derived([...new Set(worlds().filter((w) => w.crew === ui.joined?.crew).map((w) => w.site_title))]);

  function dismiss(n: Notice) { void api.dismissNotice(n.id); }
  const nm = (id: string) => world(id)?.name ?? '';
  const forks = $derived(forkWorlds(worlds()));
  const stales = $derived(staleWorlds(worlds()));
  const plays = $derived(playingWorlds(worlds()));
</script>

{#snippet close(onclick: () => void)}
  <button class="btn subtle" aria-label={t('Close')} {onclick}><Icon name="close" /></button>
{/snippet}

<!-- bars the window made after an action -->
{#each ui.bars as b (b.id)}
  {#if b.kind === 'shared'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('Shared with {c}.', { c: b.crew })}</b><br><span class="muted">{t('Friends get it within 5 minutes.')}</span></div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'takenover'}
    {@const w = world(b.world)}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('{w} is yours to play now.', { w: nm(b.world) })}</b>{#if w && b.from}<br><span class="muted">{t('You continue from {n}’s last save. In the game: {s} → {load} → {row}. If {n}’s PC comes back with newer play, the crew picks one version.', { n: b.from, s: w.site_title, load, row: gameRowText(w) })}</span>{/if}</div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'fork_chosen'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('The crew continues with {n}’s version of {w}.', { n: b.by, w: nm(b.world) })}</b>{#if b.copy}<br><span class="muted">{t('The other one stays as “{c}”. Anyone in the crew can still choose it later.', { c: nm(b.copy) })}</span>{/if}</div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'fork_switched'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('The crew now continues with {n}’s version.', { n: b.by })}</b><br><span class="muted">{t('The version you left is kept as a copy too, so nothing is lost.')}</span></div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'removed_member'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('{n} is no longer in the crew.', { n: b.name })}</b><br><span class="muted">{t('{n}’s PC can’t send or receive the crew’s worlds any more. Worlds already on it stay there.', { n: b.name })}</span><br><span class="muted">{t('The invite link changed. The new one is on the Crew page.')}</span></div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'renewed'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('New invite link made.')}</b><br><span class="muted">{app.crews.find((c) => c.crew === b.crew)?.kind === 'cloudflare' || app.crews.find((c) => c.crew === b.crew)?.kind === 'folder' ? t('The old link no longer works. Everyone who already joined stays in the crew.') : t('Send it to everyone in the crew: each of them pastes it in the app once to keep sharing.')}</span></div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'left'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('You left {crew}.', { crew: b.crew })}</b><br><span class="muted">{t('The worlds stay in your game. To come back, you need a new invite link.')}</span></div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'stepped_down'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('You no longer manage {crew}.', { crew: b.crew })}</b><br><span class="muted">{t('You can no longer remove members or make a new invite link.')}</span></div>{@render close(() => closeBar(b.id))}</div>
  {:else if b.kind === 'manager'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('{n} is now a manager.', { n: b.name })}</b><br><span class="muted">{t('{n} can now remove members, make a new invite link and make others managers.', { n: b.name })}</span></div>{@render close(() => closeBar(b.id))}</div>
  {/if}
{/each}

{#if !localOnly}
<!-- a new version of the app is ready -->
{#if ui.update?.ready && ui.updateBarClosed !== ui.update.ready}
  {@const u = ui.update}
  <div class="infobar info">
    {#if u.waiting}<span class="spin" aria-hidden="true"></span>{:else}<Icon name="renew" />{/if}
    <div class="ib-text"><b>{t('Dirt Town Sync {v} is ready.', { v: u.ready })}</b><br>
      <span class="muted">{u.waiting ? t('The app restarts as soon as your shared world is closed and nothing is being sent or received.') : u.mode === 'automatic' ? t('It installs the next time the app starts, or right now.') : t('It installs when you restart the app.')}</span></div>
    {#if !u.waiting}<button class="btn primary" onclick={restartNow}>{t('Restart now')}</button>{/if}
    {@render close(() => (ui.updateBarClosed = u.ready))}
  </div>
{/if}

<!-- storage cannot be reached -->
{#if offline}
  <div class="infobar warn"><Icon name="pcoff" /><div class="ib-text"><b>{t('Can’t reach the crew’s storage.')}</b><br><span class="muted">{t('Your saves are sent as soon as the connection is back.')}</span></div></div>
{/if}

<!-- joined a crew -->
{#if ui.joined && joinedCrew}
  {#if gettingWorlds}
    <div class="infobar info"><span class="spin" aria-hidden="true"></span><div class="ib-text"><b>{t('You joined {c}.', { c: joinedCrew.name })}</b> {t('Getting {c} worlds…', { c: ui.joined.total })}<br><span class="muted">{t('You can close this window; they keep arriving in the background.')}</span></div></div>
  {:else if ui.joined.total === 0}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('You joined {c}.', { c: joinedCrew.name })}</b><br><span class="muted">{t('No worlds are shared yet. They appear here as soon as someone shares one.')}</span></div>{@render close(() => (ui.joined = null))}</div>
  {:else}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('All {c} worlds are in your game.', { c: ui.joined.total })}</b><br><span class="muted">{joinedSites.length === 1 ? t('Find them in Dirt Town on the {site} site, under {load}.', { site: joinedSites[0], load }) : t('Find them in Dirt Town on the sites {sites}, under {load}.', { sites: names(joinedSites), load })}</span></div>{@render close(() => (ui.joined = null))}</div>
  {/if}
{/if}

<!-- the backend's news -->
{#each app.notices as n (n.id)}
  {#if n.kind === 'new_game_started'}
    {@const nw = world(n.world)}
    <div class="infobar info"><Icon name="info" /><div class="ib-text"><b>{t('New {site} game started.', { site: nw?.site_title ?? '' })}</b>{#if n.earlier_world}{' '}{t('Your earlier world “{w}” is still under {load}.', { w: shortName(world(n.earlier_world)), load })}{/if}</div>
      {#if n.earlier_world}<button class="btn" onclick={() => selectWorld(n.earlier_world!)}>{t('Show world')}</button>{/if}{@render close(() => dismiss(n))}</div>
  {:else if n.kind === 'world_arrived'}
    {@const aw = world(n.world)}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('{w} arrived from {n}.', { w: aw?.name ?? '', n: n.from })}</b><br><span class="muted">{t('Find it in Dirt Town on the {site} site, under {load}.', { site: aw?.site_title ?? '', load })}</span></div><button class="btn" onclick={() => selectWorld(n.world)}>{t('Show world')}</button>{@render close(() => dismiss(n))}</div>
  {:else if n.kind === 'mod_warning'}
    {@const mw = world(n.world)}
    {@const wd = mw?.warnings[0]}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{t('Before you play {w}', { w: mw?.name ?? '' })}</b>{#if wd && wd.kind === 'missing_mod'}<br>{t('{mod} is missing on this PC. The world was last played with it.', { mod: wd.mod_name })}{/if}</div><button class="btn" onclick={() => selectWorld(n.world)}>{t('Show world')}</button>{@render close(() => dismiss(n))}</div>
  {:else if n.kind === 'removed'}
    <div class="infobar err"><Icon name="personx" /><div class="ib-text"><b>{t('You’re no longer in {crew}.', { crew: app.crews.find((c) => c.crew === n.crew)?.name ?? n.crew })}</b><br><span class="muted">{t('Worlds from the crew stay in your game. To come back, ask for a new invite.')}</span></div>{@render close(() => dismiss(n))}</div>
  {:else if n.kind === 'link_renewed'}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{t('{crew} has a new invite link.', { crew: app.crews.find((c) => c.crew === n.crew)?.name ?? n.crew })}</b><br><span class="muted">{t('Paste the new link in the app to keep sharing.')}</span></div>{@render close(() => dismiss(n))}</div>
  {/if}
{/each}

<!-- two versions -->
{#each forks as fw (fw.world)}
  <div class="infobar err"><Icon name="fork" /><div class="ib-text"><b>{t('Two versions of {w}.', { w: fw.name })}</b> {t('{names} each played their own copy.', { names: names(fw.fork?.heads.map((h) => h.by) ?? []) })}<br><span class="muted">{t('Anyone in the crew can choose which one continues; the other is kept.')}</span></div><button class="btn primary" onclick={() => { ui.sel = fw.world; ui.page = 'fork'; }}>{t('Choose a version')}</button></div>
{/each}

<!-- who is playing, stopped responding -->
{#each stales as sw (sw.world)}
  {#if sw.state.kind === 'stopped_responding'}
    <div class="infobar warn"><Icon name="pcoff" /><div class="ib-text"><b>{t('{n}’s PC stopped responding {m} ago', { n: sw.state.name, m: fmtMinutes(minutesFrom(sw.state.silent_since)) })}</b> · {sw.name}<br><span class="muted">{t('The PC may have crashed or lost its connection. If {n} is done, you can take over and continue from the last save. Otherwise the world is free again in {m}.', { n: sw.state.name, m: fmtMinutes(minutesUntil(sw.state.free_at)) })}</span></div>
      <button class="btn primary" onclick={() => askDialog({ kind: 'takeover', world: sw.world })}><Icon name="hand" />{t('Take over…')}</button>
      {#if !useSplit() && showWorldInStale}<button class="btn" onclick={() => selectWorld(sw.world)}>{t('Show world')}</button>{/if}</div>
  {/if}
{/each}
{#if plays.length === 1 && plays[0].state.kind === 'playing'}
  {@const pw = plays[0]}
  <div class="infobar play"><Icon name="pad" /><div class="ib-text"><b>{t('{n} is playing {w}', { n: pw.state.kind === 'playing' ? pw.state.name : '', w: pw.name })}</b> · {t('since {m}', { m: pw.state.kind === 'playing' ? fmtSince(pw.state.since) : '' })}<br><span class="muted">{t('Join that game, or wait until {n} is done before you open it.', { n: pw.state.kind === 'playing' ? pw.state.name : '' })}</span></div><button class="btn" onclick={() => selectWorld(pw.world)}>{t('Show world')}</button></div>
{:else if plays.length > 1}
  <div class="infobar play"><Icon name="pad" /><div class="ib-text"><b>{t('{c} worlds are being played right now', { c: plays.length })}</b>
    <ul class="plist">{#each plays as pw (pw.world)}{#if pw.state.kind === 'playing'}<li><span>{t('{n} is playing {w}', { n: pw.state.name, w: pw.name })} · {t('since {m}', { m: fmtSince(pw.state.since) })}</span><button class="btn" onclick={() => selectWorld(pw.world)}>{t('Show world')}</button></li>{/if}{/each}</ul>
    <span class="muted">{t('Join one of these games, or wait until it’s done before you open that world.')}</span></div></div>
{/if}
{/if}

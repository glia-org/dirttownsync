<script lang="ts">
  import { fmtAgo, fmtDay, fmtPlay, fmtWhen, gameRowParts, gameWords, versionHosted, versionWho, whoText } from '../lib/format';
  import { t } from '../lib/i18n.svelte';
  import { askDialog, back, closeBar, copyOf, crew, go, kbd, me, openSteam, rename, selected, sendNow, share, ui, useSplit, crewOf } from '../lib/store.svelte';
  import { chipOf, capFirst, notSent, retryText, shortName } from '../lib/world';
  import type { Difference } from '../lib/types';
  import Bars from './Bars.svelte';
  import Chip from './Chip.svelte';
  import Icon from './Icon.svelte';

  let { inSplit }: { inSplit: boolean } = $props();
  const w = $derived(selected());
  const app = $derived(ui.app!);
  const gw = $derived(gameWords(app));
  const c = $derived(w ? crewOf(w) : undefined);
  const chip = $derived(w ? chipOf(w, !!c?.offline) : null);
  /** Not in the game yet: still arriving, or waiting for the game to close or to be updated. */
  const notInGame = $derived(!!w && ['receiving', 'waiting_for_game', 'cant_place'].includes(w.state.kind));
  const cp = $derived(w ? copyOf(w) : undefined);
  const restored = $derived(w ? ui.bars.find((b) => b.kind === 'restored' && b.world === w.world) : undefined);
  const heading = $derived(app.game.language === 'en' ? 'SITE' : 'BAUSTELLE');
  let draft = $state('');
  let sharePick = $state('');
  const pick = $derived(sharePick || app.crews[0]?.crew || '');
  let head: HTMLElement | undefined = $state();
  // Opened with the keyboard on its own page: the title takes the focus, so the next Tab is inside the details.
  $effect(() => { if (!inSplit && head && kbd.last) head.focus({ preventScroll: true }); });
  $effect(() => { if (ui.rename && w) draft = w.name_is_suggested ? '' : w.name; });
  const modWarn = (name: string) => w?.warnings.find((d) => (d.kind === 'missing_mod' || d.kind === 'other_mod_version') && d.mod_name === name);
  const oldGame = $derived(w?.warnings.find((d) => d.kind === 'older_game'));
  const thisPcVersion = $derived(w?.versions.find((v) => v.on_this_pc));
  const playBy = $derived(w && w.state.kind === 'playing' ? w.state : null);
  const opened = $derived(!!w && app.game.open_world === w.world);
  let announce = $state('');
  /** Try now: its card goes away once the world is Sending, so the focus moves to the heading and the change is announced. */
  function trySend() {
    if (!w) return;
    head?.focus({ preventScroll: true });
    announce = t('Sending…');
    void sendNow(w.world);
  }
  $effect(() => { if (w && w.state.kind !== 'sending') announce = ''; });
  const gone = $derived(w?.state.kind === 'deleted_in_game');
</script>

{#snippet warn(d: Difference)}
  {#if d.kind === 'missing_mod'}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{t('This PC doesn’t have {m}.', { m: d.mod_name })}</b><br>{t('{w} was last played with it. If you open it with “{host}” without the mod, its {mod} machines are left out while you play (they come back when someone plays with the mod), and friends who have it can’t join you.', { w: capFirst(shortName(w)), host: gw.host, mod: d.mod_name })}</div><button class="btn" onclick={() => openSteam('workshop', d.workshop_item)}><Icon name="ext" />{t('Open Workshop page')}</button></div>
  {:else if d.kind === 'other_mod_version'}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{t('Your {m} is a different version.', { m: d.mod_name })}</b><br>{t('{w} was last played with {n}’s {mod}, which differs from yours. If the game sees them as different, friends can’t join you. Get the newest one from the Workshop, or ask {n} which version they have.', { w: capFirst(shortName(w)), n: d.name, mod: d.mod_name })}</div><button class="btn" onclick={() => openSteam('workshop', d.workshop_item)}><Icon name="ext" />{t('Open Workshop page')}</button></div>
  {:else if d.kind === 'older_game'}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{t('{n} saved this world with game version {v}.', { n: d.name, v: d.needs })}</b><br>{t('This PC has {v}, which can’t open it. Update Dirt Town in Steam; until then your game shows the version from {d}.', { v: d.has, d: thisPcVersion ? fmtDay(thisPcVersion.at) : '' })}</div><button class="btn" onclick={() => openSteam('game')}><Icon name="ext" />{t('Open in Steam')}</button></div>
  {/if}
{/snippet}

{#if w && chip}
  {#if !inSplit}
    <div class="backbar"><button class="btn subtle" onclick={back}><Icon name="back" />{t('Worlds')}</button></div>
    <Bars localOnly />
  {/if}

  {#if opened && playBy}
    <div class="infobar play"><Icon name="pad" /><div class="ib-text"><b>{t('{n} is playing this world, and you just opened it too.', { n: playBy.name })}</b><br>{t('Go back to the game’s main menu before it saves (within 5 minutes), and there won’t be two versions. Or join {n}’s game instead.', { n: playBy.name })}</div></div>
  {:else if playBy && !inSplit}
    <div class="infobar play"><Icon name="pad" /><div class="ib-text"><b>{t('{n} is playing this world', { n: playBy.name })}</b><br><span class="muted">{t('If you open it too, there will be two versions and the crew has to pick one. Join that game, or wait until {n} is done.', { n: playBy.name })}</span></div></div>
  {:else if w.state.kind === 'stopped_responding' && !inSplit}
    <div class="infobar warn"><Icon name="pcoff" /><div class="ib-text"><b>{t('{n}’s PC stopped responding', { n: w.state.name })}</b></div><button class="btn primary" onclick={() => askDialog({ kind: 'takeover', world: w.world })}><Icon name="hand" />{t('Take over…')}</button></div>
  {/if}

  {#each w.warnings as d}{@render warn(d)}{/each}

  {#if ui.rename}
    <label class="lbl" for="rename-input">{t('World name')}</label>
    <div class="field">
      <!-- svelte-ignore a11y_autofocus -->
      <input class="input" id="rename-input" bind:value={draft} maxlength="60" placeholder={t('Name this world, e.g. “with Anna & Ben”')} autofocus
        onkeydown={(e) => { if (e.key === 'Enter') void rename(w.world, draft); }} />
      <button class="btn primary" onclick={() => rename(w.world, draft)}>{t('Save')}</button><button class="btn" onclick={() => (ui.rename = false)}>{t('Cancel')}</button>
    </div>
    <p class="t-cap">{t('Only for this app and your crew. The game itself shows no names.')}</p>
  {:else}
    <div class="dhead"><h2 class={w.name ? '' : 'placeholder'} tabindex="-1" bind:this={head}>{w.name || t('Name this world')}</h2>
      <button class="btn" onclick={() => (ui.rename = true)}><Icon name="pencil" />{t('Rename')}</button></div>
    {#if w.name_is_suggested && w.name}<div class="t-cap">{t('Suggested name · choose Rename to change it')}</div>{/if}
  {/if}

  <div class="dstatus"><Chip {chip} />
    {#if app.crews.length}{#if w.shared}<span class="shared"><Icon name="crew" />{t('Shared')}</span>{:else}<span class="shared"><Icon name="pc" />{t('Private')}</span>{/if}{/if}
    {#if chip.detail && chip.k !== 'play' && !notSent(w)}<span class="t-cap">{chip.detail}</span>{/if}</div>
  <div class="sr-only" aria-live="polite">{announce}</div>

  {#if restored && restored.kind === 'restored'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('Added the version of {d} as a new save.', { d: fmtDay(restored.date) })}</b><br>{t('In the game: {s} → {load} → the row “{row}”. Your current world is unchanged.', { s: w.site_title, load: gw.load, row: gameRowParts(w).join(' · ') })}</div><button class="btn subtle" aria-label={t('Close')} onclick={() => closeBar(restored.id)}><Icon name="close" /></button></div>
  {/if}

  {#if w.state.kind === 'two_versions'}
    <div class="card"><div class="btns" style="justify-content:space-between"><div style="flex:1;min-width:14em"><b>{t('Two versions')}</b><div class="t-cap">{t('Anyone in the crew can choose which one continues; the other is kept.')}</div></div>
      <button class="btn primary" onclick={() => { ui.sel = w.world; ui.page = 'fork'; }}>{t('Choose a version')}</button></div></div>
  {/if}

  {#if notSent(w)}
    <div class="card"><div class="btns" style="justify-content:space-between"><div style="flex:1;min-width:14em"><b>{t('Your newest save isn’t in the crew yet')}</b>
      <div class="t-cap">{chip.full}{#if w.state.kind === 'send_failed' && w.state.problem === 'quota'}{' '}{t('The app tries again tomorrow.')}{:else if w.state.kind === 'storage_full' || w.state.kind === 'send_failed'}{' '}{retryText(w.state.retry_at)}{/if}{#if w.state.kind === 'send_failed' && (w.state.problem === 'rejected' || w.state.problem === 'other')}{' '}{t('If it keeps failing, use Send feedback.')}{/if}</div>
      <div class="t-cap">{w.state.kind === 'too_large' && !w.state.needs_storage_update ? t('Friends keep the last version that was sent.') : t('Until then, friends get the version before it.')}</div></div>
      {#if w.state.kind === 'storage_full' || (w.state.kind === 'send_failed' && w.state.problem !== 'quota')}<button class="btn" onclick={trySend}><Icon name="renew" />{t('Try now')}</button>{/if}</div></div>
  {/if}

  {#if cp}
    <div class="card"><div class="btns" style="justify-content:space-between"><div style="flex:1;min-width:14em"><b>{t('The crew chose the other version')}</b><div class="t-cap">{t('This is {n}’s version, kept as a copy. Anyone in the crew can still make it the one that continues.', { n: cp.by })}</div></div>
      <button class="btn" onclick={() => askDialog({ kind: 'fork_switch', world: w.world })}><Icon name="fork" />{t('Continue with this version instead…')}</button></div></div>
  {/if}

  {#if gone}
    <div class="card"><div class="btns" style="justify-content:space-between"><div style="flex:1;min-width:14em"><b>{t('Deleted in game')}</b>
      <div class="t-cap">{#if w.shared}{t('This world comes back with the crew’s next save. “Play this version again” brings it back now.')}{:else if w.versions.length}{t('The save is gone from the game, but the world stays in this list. “Play this version again” brings an earlier one back.')}{:else}{t('The save is gone from the game, and no earlier version is left to play again.')}{/if}</div></div>
      <button class="btn" onclick={() => askDialog({ kind: 'remove_world', world: w.world })}><Icon name="trash" />{t('Remove from list…')}</button></div></div>
  {:else if notInGame}
    <div class="card"><div class="gamehint"><Icon name="map" /><div><b>{t('Not in your game yet')}</b>{#if chip.detail}<div class="t-cap">{chip.detail}</div>{/if}</div></div></div>
  {:else}
  <div class="card"><div class="gamehint"><Icon name="map" /><div>
    <div class="t-cap">{t('Find it in the game')}</div>
    <div class="crumbs"><span>{w.site_title}</span><span class="sep">→</span><span>{gw.load}</span><span class="sep">→</span><span>{t('this row')}</span></div>
    {#if gameRowParts(w).length}
    <div class="gametable">
      <div class="gt-site">{heading}: {w.site_title.toUpperCase()}</div>
      {#each (app.game.language === 'en' ? ['SAVED', 'SIZE', 'PLAY TIME'] : ['GESPEICHERT', 'GRÖSSE', 'SPIELZEIT']) as label}<div class="gt-h">{label}</div>{/each}
      {#each gameRowParts(w) as part}<div class="gt-v">{part}</div>{/each}
    </div>
    {/if}</div></div></div>
  {/if}

  {#if !(gone && !w.shared)}
  {#if app.crews.length}
    {#if w.shared && c}
      <div class="card"><div class="btns" style="justify-content:space-between"><div style="flex:1;min-width:14em"><b>{t('Shared with {c}', { c: c.name })}</b><div class="t-cap">{t('After each save, friends get the newest version within 5 minutes.')}</div></div>
        {#if !cp}<button class="btn" onclick={() => askDialog({ kind: 'unshare', world: w.world })}><Icon name="prohibit" />{t('Stop sharing…')}</button>{/if}</div></div>
    {:else}
      <div class="card"><div class="btns" style="justify-content:space-between"><div style="flex:1;min-width:14em"><b>{t('Only on this PC')}</b><div class="t-cap">{t('Share it so friends can continue it. After each save, they get the newest version within 5 minutes.')}</div></div>
        <div class="sharebox">
          {#if app.crews.length > 1}<label class="t-cap" for="share-crew">{t('Crew')}</label><select id="share-crew" class="langsel" value={pick} onchange={(e) => (sharePick = e.currentTarget.value)}>{#each app.crews as cr}<option value={cr.crew}>{cr.name}</option>{/each}</select>{/if}
          <button class="btn primary" onclick={() => share(w.world, pick)}><Icon name="share" />{t('Share with crew')}</button></div></div></div>
    {/if}
  {:else}
    <div class="card"><b>{t('Only on this PC')}</b><div class="t-cap">{t('Create or join a crew to share it with friends.')}</div></div>
  {/if}
  {/if}

  <div class="section"><h3>{t('Last played')}</h3>
    <dl class="facts">
      {#if w.last_played}
        <dt>{t('When')}</dt><dd>{fmtWhen(w.last_played.at)} ({fmtAgo(w.last_played.at)})</dd>
        <dt>{t('By')}</dt><dd>{whoText(w.last_played, me())}</dd>
      {/if}
      <dt>{t('Play time')}</dt><dd>{fmtPlay(w.play_ticks)}</dd>
      <dt>{t('Game version')}</dt><dd>{w.game_version ?? ''}{#if oldGame && oldGame.kind === 'older_game'}{' '}<span class="chip k-wait"><Icon name="warn" />{t('this PC has {v}', { v: oldGame.has })}</span>{/if}</dd>
      <dt>{t('Mods')}</dt><dd><div class="modchips">
        {#if w.mods.length === 0}–{/if}
        {#each w.mods as m}
          {@const mw = modWarn(m.name)}
          {#if mw && mw.kind === 'missing_mod'}<span class="mod" style="color:var(--wait)"><Icon name="warn" />{m.name} · {t('missing here')}</span>
          {:else if mw}<span class="mod" style="color:var(--wait)"><Icon name="warn" />{m.name} · {t('other version here')}</span>
          {:else}<span class="mod"><Icon name="puzzle" />{m.name}</span>{/if}
        {/each}</div></dd>
    </dl></div>

  {#if w.versions.length}
  <div class="section"><h3>{t('Earlier versions')}</h3>
    <p class="t-cap">{app.crews.length ? t('One for each time it was played: the game’s own backups on this PC, and the crew’s last 5. Playing one again adds it as a new save; nothing is overwritten.') : t('One for each time it was played: the game’s own backups on this PC. Playing one again adds it as a new save; nothing is overwritten.')}</p>
    <div class="card" style="padding-top:.2em;padding-bottom:.2em"><div class="hist">
      {#each w.versions as v (v.id)}
        <div class="hrow"><div><span class="hwhen">{fmtWhen(v.at)}</span> <span class="where">{#if v.on_this_pc}<span>{t('On this PC')}</span>{/if}{#if v.in_crew}<span>{t('In the crew')}</span>{/if}</span></div>
          <div class="hmeta">{versionWho(v, me(), versionHosted(v, w.last_played))} · {t('play time {p}', { p: fmtPlay(v.play_ticks) })}</div>
          <div class="hact">{#if v.current}<span class="t-cap">{t('Current')}</span>{:else}<button class="btn" onclick={() => askDialog({ kind: 'restore', world: w.world, version: v.id })}><Icon name="restore" />{t('Play this version again…')}</button>{/if}</div></div>
      {/each}</div></div></div>
  {/if}
{/if}

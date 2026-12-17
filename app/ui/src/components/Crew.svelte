<script lang="ts">
  import { crewStorage, creatorName, fmtMB, fmtMinutes, fmtSize, fmtTime, minutesFrom, names, pcLabel } from '../lib/format';
  import { t } from '../lib/i18n.svelte';
  import { askDialog, copyInvite, crew, inviteHowTo, openSteam, retryStorageUpdate, storageProblem, isStorageAccessLost, ui } from '../lib/store.svelte';
  import type { CrewView, Difference, MemberView } from '../lib/types';
  import Bars from './Bars.svelte';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';

  const app = $derived(ui.app!);
  const c = $derived(crew() as CrewView);
  const worldsOf = $derived(app.worlds.filter((w) => w.crew === c.crew));
  const drive = $derived(c.kind === 'one_drive' || c.kind === 'dropbox' || c.kind === 'google_drive');
  const managers = $derived(c.members.filter((m) => m.manager));
  const colors = ['#9a4f1c', '#5f6b1f', '#46586a', '#8e3b2a', '#86600e', '#4a4a48', '#3f6b4a'];
  const creator = $derived(creatorName(c));
  const used = $derived(worldsOf.reduce((n, w) => n + w.size * Math.max(1, w.versions.filter((v) => v.in_crew).length), 0));
  const iSetUp = $derived(c.members.find((m) => m.is_me)?.name === creator);
  const list = (xs: string[]) => xs.join(', ');
  const mask = (l: string) => (l.includes('#') ? l.replace(/#.*$/, '#••••••••') : l.replace(/[^.]+$/, '••••••••'));
  const gameMods = $derived(list(app.game.mods.map((m) => m.name)));
  /** From this share of the crew's storage on, managers see a warning. */
  const NEARLY_FULL = 0.8;
  const store = $derived(c?.me_manager ? c.storage : null);
  const share = $derived(store ? Math.min(1, store.used_bytes / Math.max(1, store.limit_bytes)) : 0);
  /** Rounded down, so "100 %" means full. */
  const pct = $derived(share >= 1 ? 100 : Math.floor(share * 100));
  let retrying = $state(false);
  let announce = $state('');
  /** Try now: its button goes away or is disabled, so the focus moves to the page heading and the result is announced. */
  async function retryUpdate() {
    retrying = true;
    announce = t('Updating the crew’s storage…');
    const h = document.querySelector<HTMLElement>('.page .t-title');
    if (h) { h.tabIndex = -1; h.focus({ preventScroll: true }); }
    const ok = await retryStorageUpdate(c.crew);
    retrying = false;
    announce = ok ? t('The crew’s storage is updated.') : '';
  }
  let storeSec = $state<HTMLElement>();
  function toStorage() { storeSec?.scrollIntoView({ block: 'start' }); storeSec?.focus({ preventScroll: true }); }

  function diffText(d: Difference): string {
    switch (d.kind) {
      case 'update_waiting': return t('game update waiting in Steam');
      case 'older_game': return t('different game version ({v})', { v: d.has });
      case 'missing_mod': return t('no {mod}', { mod: d.mod_name });
      case 'other_mod_version': return t('different version of {mod}', { mod: d.mod_name });
    }
  }
  const isMod = (d: Difference) => d.kind === 'missing_mod' || d.kind === 'other_mod_version';

  function seen(m: MemberView): string {
    if (m.is_me) return t('Online');
    const pw = m.playing ? app.worlds.find((w) => w.world === m.playing) : undefined;
    if (pw?.state.kind === 'stopped_responding') return t('PC stopped responding {m} ago', { m: fmtMinutes(minutesFrom(pw.state.silent_since)) });
    if (pw) return t('Playing {w}', { w: pw.name });
    if (m.online) return t('Online');
    if (!m.last_seen) return t('Offline');
    const d = new Date(m.last_seen), n = new Date();
    const days = Math.round((Date.UTC(n.getFullYear(), n.getMonth(), n.getDate()) - Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())) / 86400000);
    if (days === 0) return t('Last seen today, {t}', { t: fmtTime(m.last_seen) });
    if (days === 1) return t('Last seen yesterday, {t}', { t: fmtTime(m.last_seen) });
    return t('Last seen {d} days ago', { d: days });
  }
  const pres = (m: MemberView) => (m.playing ? 'playing' : m.online || m.is_me ? 'on' : 'off');
  function mods(m: MemberView): string {
    const other = c.differences.filter((d) => d.device === m.device && d.kind === 'other_mod_version');
    return list(m.mods.map((x) => (other.some((d) => d.kind === 'other_mod_version' && d.mod_name === x.name) ? `${x.name} ${t('(different version)')}` : x.name))) || '–';
  }
</script>

{#if c}
<div class="page">
  <div class="sr-only" aria-live="polite">{announce}</div>
  <div class="pagehead"><div class="grow"><Title text={c.name} />
    <div class="t-cap">{t('{c} members', { c: c.members.length })} · {worldsOf.length === 1 ? t('1 shared world') : t('{c} shared worlds', { c: worldsOf.length })} · {t('stored in {s}', { s: crewStorage(c, creator) })}</div></div></div>
  {#if app.crews.length > 1}
    <div class="btns" style="margin-bottom:.8em">{#each app.crews as cr}<button class="btn" class:primary={cr.crew === c.crew} aria-pressed={cr.crew === c.crew} onclick={() => (ui.crewSel = cr.crew)}>{cr.name}</button>{/each}</div>
  {/if}
  {#if store && share >= NEARLY_FULL}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{share >= 1 ? t('The crew’s storage is full.') : t('The crew’s storage is nearly full ({p} %).', { p: pct })}</b></div>
      <button class="btn" onclick={toStorage}>{t('Show crew storage')}</button></div>
  {/if}
  <Bars localOnly />
  {#if c.storage_update_failed}
    <div class="infobar warn"><Icon name="warn" /><div class="ib-text"><b>{t('Couldn’t update the crew’s storage.')}</b><br><span class="muted">{storageProblem(c.storage_update_failed)}</span></div>
      {#if !isStorageAccessLost(c.storage_update_failed)}<button class="btn" disabled={retrying} onclick={retryUpdate}><Icon name="renew" />{retrying ? t('Trying…') : t('Try now')}</button>{/if}</div>
  {/if}

  {#if c.differences.length === 0}
    <div class="card readybox" style="color:var(--ok)"><Icon name="checkc" /><div style="color:var(--text)"><b>{t('Ready to play together')}</b><div class="t-cap">{t('Everyone seen in the last 14 days has game version {v} and the same mods: {m}.', { v: app.game.version ?? '', m: gameMods })}</div></div></div>
  {:else}
    <div class="card att-card"><div class="readybox" style="margin-bottom:.4em"><span class="rb-ic" style="color:var(--wait)"><Icon name="warn" /></span><div><b>{t('Not ready to play together yet')}</b><div class="t-cap">{t('The game only lets you play together when everyone has the same game version and mods.')}</div></div></div>
      {#each c.differences as d}
        <div class="diff"><Icon name={isMod(d) ? 'puzzle' : 'warn'} /><div class="grow"><b>{d.name}:</b> {diffText(d)}</div>
          {#if isMod(d) && (d.kind === 'missing_mod' || d.kind === 'other_mod_version')}<button class="btn" onclick={() => openSteam('workshop', d.workshop_item)}><Icon name="ext" />{t('Open Workshop page')}</button>
          {:else}<button class="btn" onclick={() => openSteam('game')}><Icon name="ext" />{t('Open in Steam')}</button>{/if}</div>
      {/each}</div>
  {/if}

  <div class="section"><h3>{t('Members')}</h3>
    <p class="t-cap" style="margin:-.2em 0 .5em">{c.me_manager ? t('Managers can remove members, make a new invite link and make others managers.') : t('Managed by {names}. Ask them to remove a member or make a new invite link.', { names: names(managers.map((m) => m.name)) })}</p>
    {#if drive && c.me_manager}<p class="t-cap" style="margin:-.2em 0 .5em">{t('With OneDrive, a single member can’t be removed. Make a new link instead: everyone else pastes it in the app once to stay in the crew.')}</p>{/if}
    <div class="members">
      {#each c.members as m, i (m.device)}
        <div class="member"><span class="avatar" style="background:{colors[i % colors.length]}">{m.name[0]}<span class="pres {pres(m)}"></span></span>
          <div class="grow"><b>{m.is_me ? t('You ({n})', { n: m.name }) : m.name}</b>{#if m.manager}{' '}<span class="badge">{t('Manager')}</span>{/if}<div class="t-cap">{seen(m)} · {m.is_me ? t('This PC') : pcLabel(m.platform)}</div></div>
          <div class="t-cap mcol">{t('Game version {v}', { v: (m.game_version ?? '') + (m.update_waiting ? ' · ' + t('update waiting in Steam') : '') })}<br>{t('Mods: {m}', { m: mods(m) })}</div>
          {#if c.me_manager && !drive}
            <span class="mact">
              {#if !m.manager}<button class="btn" onclick={() => askDialog({ kind: 'make_manager', crew: c.crew, device: m.device })}><Icon name="manager" />{t('Make manager…')}</button>{/if}
              {#if !m.is_me}<button class="btn" onclick={() => askDialog({ kind: 'remove', crew: c.crew, device: m.device })}><Icon name="personx" />{t('Remove…')}</button>
              {:else if m.manager && managers.length > 1}<button class="btn" onclick={() => askDialog({ kind: 'step_down', crew: c.crew })}><Icon name="signout" />{t('Step down…')}</button>{/if}
            </span>
          {/if}
        </div>
      {/each}
    </div>
    <p class="t-cap" style="margin-top:.5em">{t('Green: online. Purple: playing a crew world. Grey: offline.')}</p></div>

  {#if c.me_manager}
    <div class="section"><h3>{t('Invite friends')}</h3><div class="card">
      {#if c.invite_link}
        <div class="field"><div class="invite" id="invite-text">{mask(c.invite_link)}</div>
          <button class="btn primary" onclick={() => copyInvite(c.invite_link)}><Icon name="copy" />{t('Copy invite')}</button></div>
        <p class="t-cap" style="margin-top:.6em">{inviteHowTo()} {t('Anyone with this link can join and play the crew’s worlds.')}</p>
      {:else}
        <p class="t-cap">{t('Only the manager who made the current link can show it. Make a new link to get one you can copy.')}</p>
      {/if}
      <div class="btns" style="margin-top:.4em"><button class="btn" onclick={() => askDialog({ kind: 'renew', crew: c.crew })}><Icon name="renew" />{t('Make a new link…')}</button><span class="t-cap">{drive ? t('With OneDrive, everyone has to paste the new link in the app once.') : t('Only the link changes; members stay connected.')}</span></div></div></div>
  {/if}

  {#if store}
    <div class="section"><h3 tabindex="-1" bind:this={storeSec}>{t('Crew storage')}</h3><div class="card">
      <div class="storehead"><b>{t('{u} of {l} used', { u: fmtSize(store.used_bytes), l: fmtSize(store.limit_bytes) })}</b><span class="t-cap">{pct} %</span></div>
      <div class="progress storebar" role="meter" aria-label={t('Crew storage')} aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct} aria-valuetext={t('{u} of {l} used', { u: fmtSize(store.used_bytes), l: fmtSize(store.limit_bytes) })}><i style="width:{share * 100}%"></i></div>
      {#if store.biggest.length}
        <div class="t-cap">{t('Biggest worlds, including earlier versions')}</div>
        <ul class="storelist">{#each store.biggest.slice(0, 3) as w}<li><span class="grow">{w.name}</span><span class="t-cap">{fmtSize(w.bytes)}</span></li>{/each}</ul>
      {/if}
      {#if share >= NEARLY_FULL}
        <div class="infobar warn storewarn"><Icon name="warn" /><div class="ib-text">{t('The crew’s storage is nearly full. The app keeps the 5 newest versions of each world and removes older ones by itself, so there is nothing to delete. If it fills up, new saves wait until there is room.')}{#if creator && !iSetUp}{' '}{t('{creator} set up the storage.', { creator })}{/if}</div></div>
      {/if}
    </div></div>
  {/if}

  <div class="section"><h3>{t('Where the worlds are stored')}</h3><div class="setrow"><Icon name={drive || c.kind === 'folder' ? 'folder' : 'cloud'} /><div class="grow"><b>{crewStorage(c, creator)}</b><div class="desc">{#if !store}{t('{u} used', { u: fmtMB(used) })}{' · '}{/if}{c.kind === 'cloudflare' ? t('free plan') : t('in its own folder')} · {t('each world keeps its last 5 versions here')}</div></div>
    {#if creator}<span class="t-cap">{c.members.find((m) => m.is_me)?.name === creator ? t('Set up by you') : t('Set up by {n}', { n: creator })}</span>{/if}</div></div>
</div>
{/if}

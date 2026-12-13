<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { startCreate, startJoin, ui } from '../lib/store.svelte';
  import Bars from './Bars.svelte';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';
  import WorldList from './WorldList.svelte';

  let { crewTab = false }: { crewTab?: boolean } = $props();
  const app = $derived(ui.app!);
  const sites = $derived(new Set(app.worlds.map((w) => w.site)).size);
  const counts = $derived(`${app.worlds.length === 1 ? t('1 world') : t('{c} worlds', { c: app.worlds.length })} ${sites === 1 ? t('on 1 site') : t('on {k} sites', { k: sites })}`);
</script>

<div class="page">
  <div class="pagehead"><div class="grow"><Title text={crewTab ? t('Crew') : t('Welcome')} /></div></div>
  <Bars />
  {#if app.game.found}
    <div class="card"><div class="found"><Icon name="checkc" />{t('Dirt Town {v} found', { v: app.game.version ?? '' })}</div>
      <div class="t-cap" style="margin-top:.2em">{t('Steam account {a}', { a: app.game.account_id ?? '' })} · {app.worlds.length ? counts : t('no saves yet')}</div></div>
  {:else}
    <div class="card"><div class="found warn"><Icon name="warn" />{t('Dirt Town wasn’t found on this PC.')}</div><div class="t-cap" style="margin-top:.2em">{t('Start the game once, then open this app again.')}</div></div>
  {/if}
  <div class="section"><h3>{t('Play your worlds with friends')}</h3><p class="muted">{t('A crew is a group of friends who share worlds: whoever played last sends the world, and everyone else can continue it.')}</p>
    <div class="twocol stack-mid">
      <div class="card"><b>{t('Create a crew')}</b><p class="t-cap">{t('You choose where the worlds are stored. Your friends need the app and your invite link, no account.')}</p>
        <div class="btns" style="margin-top:.7em"><button class="btn primary" onclick={startCreate}><Icon name="plus" />{t('Create a crew')}</button></div></div>
      <div class="card"><b>{t('Join a friend’s crew')}</b><p class="t-cap">{t('Got an invite link from a friend? Paste it here.')}</p>
        <div class="field" style="margin-top:.7em"><input class="input" id="paste-invite" bind:value={ui.pasteLink} placeholder={t('Paste the invite link')} aria-label={t('Invite link')} onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void startJoin(ui.pasteLink); } }} /><button class="btn" onclick={() => startJoin(ui.pasteLink)}>{t('Join…')}</button></div>
        {#if ui.joinError}<div class="err-text">{ui.joinError}</div>{/if}</div>
    </div></div>
  {#if !crewTab}
    {#if app.worlds.length === 0}
      <div class="section"><h3>{t('Your worlds')}</h3><div class="card muted">{t('No Dirt Town saves on this PC yet. Worlds from a crew appear here once you join.')}</div></div>
    {:else}
      <div class="section"><h3>{t('Your worlds on this PC')}</h3><p class="t-cap">{t('The app keeps them findable and keeps their earlier versions, with or without a crew.')}</p><WorldList /></div>
    {/if}
  {/if}
</div>

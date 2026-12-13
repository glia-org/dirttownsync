<script lang="ts">
  import { crewStorage, creatorName } from '../lib/format';
  import { i18n, t } from '../lib/i18n.svelte';
  import { askDialog, go, setSetting, startCreate, startJoin, ui } from '../lib/store.svelte';
  import type { Language } from '../lib/types';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';

  const app = $derived(ui.app!);
  const s = $derived(app.settings);
  const gameLang = $derived(app.game.language === 'en' ? t('English') : t('German'));
  const gw = $derived(app.game.language === 'en' ? 'Load' : 'Laden');
  const langChoice = $derived(s.language ?? 'system');
  function pickLang(v: string) { void setSetting({ language: v === 'system' ? null : (v as Language) }); }
</script>

{#snippet toggle(on: boolean, label: string, onclick: () => void)}
  <button class="toggle" role="switch" aria-checked={on} aria-label={label} {onclick}><span class="tl">{on ? t('On') : t('Off')}</span><span class="track"></span></button>
{/snippet}

<div class="page">
  <Title text={t('Settings')} style="margin-bottom:.8em" />
  <div class="section" style="margin-top:0"><h3>{t('Game')}</h3>
    {#if app.game.found}
      <div class="setrow"><Icon name="checkc" /><div class="grow"><b>{t('Dirt Town {v} found', { v: app.game.version ?? '' })}</b><div class="desc">{t('Saves: {p}', { p: app.game.saves_folder ?? '' })}</div></div></div>
      <div class="setrow"><Icon name="person" /><div class="grow"><b>{t('Steam account')}</b><div class="desc">{app.game.account_id} · {t('the account that last played on this {d}', { d: t('PC') })}</div></div></div>
      <div class="setrow"><Icon name="info" /><div class="grow"><b>{t('Game language')}</b><div class="desc">{t('{l}, as set in the game. Hints use the game’s own words, like “{load}”.', { l: gameLang, load: gw })}</div></div></div>
    {:else}
      <div class="setrow"><Icon name="warn" /><div class="grow"><b>{t('Dirt Town wasn’t found on this PC.')}</b><div class="desc">{t('Start the game once, or choose its save folder.')}</div></div></div>
    {/if}
  </div>
  <div class="section"><h3>{t('Language')}</h3>
    <div class="setrow"><Icon name="info" /><div class="grow"><b>{t('Language')}</b><div class="desc">{t('System follows the language of this PC.')}</div></div>
      <select class="langsel" aria-label={t('Language')} value={langChoice} onchange={(e) => pickLang(e.currentTarget.value)}>
        <option value="system">{t('System')}</option><option value="en">English</option><option value="de">Deutsch</option></select></div></div>
  <div class="section"><h3>{t('Sharing')}</h3>
    <div class="setrow"><Icon name="power" /><div class="grow"><b>{t('Start with Windows')}</b><div class="desc">{t('Worlds are only sent and received while the app runs. It waits in the system tray.')}</div></div>{@render toggle(s.start_with_system, t('Start with Windows'), () => setSetting({ start_with_system: !s.start_with_system }))}</div>
    <div class="setrow"><Icon name="share" /><div class="grow"><b>{t('Share new games with the crew automatically')}</b><div class="desc">{t('When off, a new game stays on this {d} until you share it.', { d: t('PC') })}</div></div>{@render toggle(s.share_new_automatically, t('Share new games with the crew automatically'), () => setSetting({ share_new_automatically: !s.share_new_automatically }))}</div></div>
  <div class="section"><h3>{t('Crews')}</h3>
    {#each app.crews as c (c.crew)}
      <div class="setrow"><Icon name="crew" /><div class="grow"><b>{c.name}</b><div class="desc">{t('{c} members', { c: c.members.length })} · {t('stored in {s}', { s: crewStorage(c, creatorName(c)) })}</div></div>
        <button class="btn" onclick={() => { ui.crewSel = c.crew; go('crew'); }}>{t('Open')}</button><button class="btn danger" onclick={() => askDialog({ kind: 'leave', crew: c.crew })}>{t('Leave crew…')}</button></div>
    {/each}
    <div class="setrow"><Icon name="invite" /><div class="grow"><b>{t('Join another crew')}</b><div class="field" style="margin-top:.4em"><input class="input" bind:value={ui.pasteLink} placeholder={t('Paste the invite link')} aria-label={t('Invite link')} onkeydown={(e) => { if (e.key === 'Enter') void startJoin(ui.pasteLink); }} /><button class="btn" onclick={() => startJoin(ui.pasteLink)}>{t('Join')}</button></div>{#if ui.joinError}<div class="err-text">{ui.joinError}</div>{/if}</div></div>
    <div class="setrow"><Icon name="plus" /><div class="grow"><b>{t('Create another crew')}</b></div><button class="btn" onclick={startCreate}>{t('Create a crew')}</button></div></div>
  <div class="section"><h3>{t('About')}</h3><div class="setrow"><Icon name="info" /><div class="grow"><b>Dirt Town Sync 0.1.0</b><div class="desc">{t('not made by the makers of Dirt Town')}</div></div></div></div>
</div>

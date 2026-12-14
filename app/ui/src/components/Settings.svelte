<script lang="ts">
  import { crewStorage, creatorName } from '../lib/format';
  import { i18n, t } from '../lib/i18n.svelte';
  import { askDialog, checkUpdatesNow, copyDiagnostics, go, openPrivacy, openReport, restartNow, setCrashMode, setSetting, setUpdateMode, startCreate, startJoin, ui } from '../lib/store.svelte';
  import type { CrashMode, Language, UpdateMode } from '../lib/types';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';

  const app = $derived(ui.app!);
  const s = $derived(app.settings);
  const gameLang = $derived(app.game.language === 'en' ? t('English') : t('German'));
  const gw = $derived(app.game.language === 'en' ? 'Load' : 'Laden');
  const langChoice = $derived(s.language ?? 'system');
  function pickLang(v: string) { void setSetting({ language: v === 'system' ? null : (v as Language) }); }
  const up = $derived(ui.update);
  const updateLine = $derived(
    !up ? '' :
    up.checking ? t('Looking for a new version…') :
    up.waiting ? t('The app restarts as soon as your shared world is closed and nothing is being sent or received.') :
    up.ready ? t('Dirt Town Sync {v} is ready.', { v: up.ready }) :
    up.outcome === 'up_to_date' ? t('You have the latest version.') :
    up.outcome === 'failed' ? t('Couldn’t look for a new version just now. Try again later.') :
    up.mode === 'off' ? t('Not looking for new versions.') : t('Looks for a new version when the app starts and every few hours.')
  );
  const modeLine = $derived(
    up?.mode === 'off' ? t('The app never looks for new versions. Use “Check now” when you want one.') :
    up?.mode === 'tell_me' ? t('A new version downloads in the background. You choose when to restart; nothing is installed on its own.') :
    t('A new version downloads in the background and installs the next time the app starts. It never interrupts a game or a transfer.')
  );
  const rep = $derived(ui.reportInfo);
  const crashLine = $derived(
    !rep?.can_send ? t('Crash reports stay on this PC: reporting isn’t set up in this build.') :
    rep.crash_mode === 'always' ? t('After a crash, the report is sent at the next start without asking.') :
    rep.crash_mode === 'never' ? t('Crash reports stay on this PC and are never sent.') :
    t('After a crash, the app shows you the report at the next start and asks before sending it.')
  );
</script>

{#snippet toggle(on: boolean, label: string, onclick: () => void)}
  <button class="toggle" role="switch" aria-checked={on} aria-label={label} {onclick}><span class="tl">{on ? t('On') : t('Off')}</span><span class="track"></span></button>
{/snippet}

<div class="page">
  <Title text={t('Settings')} style="margin-bottom:.8em" />
  <div class="section" style="margin-top:0"><h3>{t('Game')}</h3>
    {#if app.game.found}
      <div class="setrow"><Icon name="checkc" cls="ok" /><div class="grow"><b>{t('Dirt Town {v} found', { v: app.game.version ?? '' })}</b><div class="desc">{t('Saves: {p}', { p: app.game.saves_folder ?? '' })}</div></div></div>
      <div class="setrow"><Icon name="steam" /><div class="grow"><b>{t('Steam account')}</b><div class="desc">{app.game.account_id} · {t('the account that last played on this {d}', { d: t('PC') })}</div></div></div>
      <div class="setrow"><Icon name="pad" /><div class="grow"><b>{t('Game language')}</b><div class="desc">{t('{l}, as set in the game. Hints use the game’s own words, like “{load}”.', { l: gameLang, load: gw })}</div></div></div>
    {:else}
      <div class="setrow"><Icon name="warn" cls="warn" /><div class="grow"><b>{t('Dirt Town wasn’t found on this PC.')}</b><div class="desc">{t('Start the game once, then open this app again.')}</div></div></div>
    {/if}
  </div>
  <div class="section"><h3>{t('Language')}</h3>
    <div class="setrow"><Icon name="lang" /><div class="grow"><b>{t('App language')}</b><div class="desc">{t('System follows the language of this PC.')}</div></div>
      <select class="langsel" aria-label={t('App language')} value={langChoice} onchange={(e) => pickLang(e.currentTarget.value)}>
        <option value="system">{t('System')}</option><option value="en">English</option><option value="de">Deutsch</option></select></div></div>
  <div class="section"><h3>{t('Sharing')}</h3>
    <div class="setrow"><Icon name="power" /><div class="grow"><b>{t('Start with Windows')}</b><div class="desc">{t('Opens Dirt Town Sync in the tray when you sign in, so worlds arrive before you start the game.')}</div></div>{@render toggle(s.start_with_system, t('Start with Windows'), () => setSetting({ start_with_system: !s.start_with_system }))}</div>
    <div class="setrow"><Icon name="share" /><div class="grow"><b>{t('Share new games with the crew automatically')}</b><div class="desc">{t('When off, a new game stays on this {d} until you share it.', { d: t('PC') })}</div></div>{@render toggle(s.share_new_automatically, t('Share new games with the crew automatically'), () => setSetting({ share_new_automatically: !s.share_new_automatically }))}</div></div>
  <div class="section"><h3>{t('Crews')}</h3>
    {#each app.crews as c (c.crew)}
      <div class="setrow"><Icon name="crew" /><div class="grow"><b>{c.name}</b><div class="desc">{t('{c} members', { c: c.members.length })} · {t('stored in {s}', { s: crewStorage(c, creatorName(c)) })}</div></div>
        <button class="btn" onclick={() => { ui.crewSel = c.crew; go('crew'); }}>{t('Open')}</button><button class="btn danger" onclick={() => askDialog({ kind: 'leave', crew: c.crew })}>{t('Leave crew…')}</button></div>
    {/each}
    <div class="setrow"><Icon name="invite" /><div class="grow"><b>{t('Join another crew')}</b><div class="field" style="margin-top:.4em"><input class="input" bind:value={ui.pasteLink} placeholder={t('Paste the invite link')} aria-label={t('Invite link')} onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void startJoin(ui.pasteLink); } }} /><button class="btn" onclick={() => startJoin(ui.pasteLink)}>{t('Join…')}</button></div>{#if ui.joinError}<div class="err-text">{ui.joinError}</div>{/if}</div></div>
    <div class="setrow"><Icon name="plus" /><div class="grow"><b>{t('Create another crew')}</b></div><button class="btn" onclick={startCreate}>{t('Create a crew')}</button></div></div>
  {#if up}
  <div class="section" id="updates" tabindex="-1"><h3>{t('Updates')}</h3>
    <div class="setrow"><Icon name="renew" /><div class="grow"><b>{t('Check for updates')}</b><div class="desc" aria-live="polite">{updateLine}</div></div>
      {#if up.ready && !up.waiting}<button class="btn primary" id="update-restart" onclick={restartNow}>{t('Restart now')}</button>{/if}
      <button class="btn" disabled={up.checking} onclick={checkUpdatesNow}>{up.checking ? t('Checking…') : t('Check now')}</button></div>
    <div class="setrow"><Icon name="down" /><div class="grow"><b>{t('New versions')}</b><div class="desc">{modeLine}</div></div>
      <select class="langsel" aria-label={t('New versions')} value={up.mode} onchange={(e) => setUpdateMode(e.currentTarget.value as UpdateMode)}>
        <option value="automatic">{t('Automatic')}</option><option value="tell_me">{t('Tell me only')}</option><option value="off">{t('Off')}</option></select></div></div>
  {/if}
  {#if rep}
  <div class="section" id="reports"><h3>{t('Reports')}</h3>
    <div class="setrow" class:off={!rep.can_send}><Icon name="report" /><div class="grow"><b>{t('Report a problem or idea')}</b>
      <div class="desc">{rep.can_send ? t('Tell the person who makes Dirt Town Sync about a problem or an idea. Nothing is sent unless you press Send.') : t('Reporting isn’t set up in this build. Copy the report and send it to whoever gave you Dirt Town Sync.')}</div></div>
      {#if !rep.can_send}<button class="btn" onclick={copyDiagnostics}>{t('Copy diagnostics')}</button>{/if}
      <button class="btn" disabled={!rep.can_send} onclick={openReport}>{t('Report…')}</button></div>
    <div class="setrow"><Icon name="bug" /><div class="grow"><b>{t('Crash reports')}</b><div class="desc">{crashLine}</div></div>
      <select class="langsel" aria-label={t('Crash reports')} disabled={!rep.can_send} value={rep.crash_mode} onchange={(e) => setCrashMode(e.currentTarget.value as CrashMode)}>
        <option value="ask">{t('Ask after a crash')}</option><option value="always">{t('Always send')}</option><option value="never">{t('Never')}</option></select></div>
    <div class="setrow"><Icon name="shield" /><div class="grow"><b>{t('Privacy')}</b><div class="desc">{t('What a report holds, who receives it and how to have it deleted.')}</div></div>
      <button class="btn" onclick={openPrivacy}>{t('Read')}</button></div></div>
  {/if}
  <div class="section"><h3>{t('About')}</h3><div class="setrow"><Icon name="info" /><div class="grow"><b>Dirt Town Sync {up?.version ?? ''}</b><div class="desc">{t('Not made by the makers of Dirt Town.')}</div></div></div></div>
</div>

<style>
  .setrow.off > :global(svg) { opacity: .55; }
</style>

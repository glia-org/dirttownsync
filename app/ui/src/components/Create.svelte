<script lang="ts">
  import { api } from '../lib/api';
  import { fmtAgo, fmtPlay } from '../lib/format';
  import { t } from '../lib/i18n.svelte';
  import { copyInvite, createCloudflare, createFolder, finishCreate, inviteHowTo, noCrew, openWeb, ui, crew } from '../lib/store.svelte';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';

  const c = $derived(ui.create);
  const app = $derived(ui.app!);
  const STEPS = ['Where', 'Set up', 'Name', 'Invite'];
  // The setup runs after the name is given, so while it runs "Name" is done and the invite is what is being made.
  const stepIndex = $derived(c.step === 'where' ? 0 : ['cf-account', 'cf-token', 'cf-paste', 'folder'].includes(c.step) ? 1 : c.step === 'name' ? 2 : 3);
  async function openTokenPage() { await openWeb(await api.tokenPageUrl()); }
  const STORES = [
    { id: 'cf', t: 'Your own Cloudflare account', rec: true, d: 'Free, about 5 minutes to set up. A small storage place made just for your crew. You can remove single members later.', need: 'You need: a free Cloudflare account (e-mail address only, no payment card).' },
    { id: 'onedrive', t: 'OneDrive', d: 'Uses a folder of its own in your OneDrive and counts against its space. The app can’t see your other files.', need: 'You need: a Microsoft account.' },
    { id: 'dropbox', t: 'Dropbox', d: 'Uses a folder of its own in your Dropbox and counts against its space.', need: 'You need: a Dropbox account.' },
    { id: 'gdrive', t: 'Google Drive', d: 'Uses files of its own in your Google Drive and counts against its space.', need: 'You need: a Google account.' }
  ] as const;
  const CHECK = [
    ['checking_token', 'Token accepted', 'Couldn’t check the token'], ['uploading', 'Storage created in your Cloudflare account', 'Couldn’t create the storage'],
    ['starting', 'Turning on its web address', 'Couldn’t turn on the web address'], ['ready', 'Making your first invite link', 'Couldn’t make the first invite link']
  ] as const;
  const doneIdx = $derived(c.step === 'done' || c.progressStep === 'ready' ? CHECK.length : Math.max(0, CHECK.findIndex(([id]) => id === c.progressStep)));
  const link = $derived(c.link || crew()?.invite_link || '');
  const mask = (l: string) => (l.includes('#') ? l.replace(/#.*$/, '#••••••••') : l.replace(/[^.]+$/, '••••••••'));
  const newCrew = $derived(app.crews[app.crews.length - 1]);
  const names = $derived(app.worlds.filter((w) => !w.crew));
  const pct = $derived(Math.round((c.progress || 0) * 100));
  const nameOk = $derived(c.name.trim().length >= 1 && c.name.trim().length <= 40);
</script>

{#snippet foot(backTo: string | null, nextTo: string | null, label: string, opts: { primary?: boolean; disabled?: boolean; action?: () => void } = {})}
  <div class="wizfoot">
    {#if backTo}<button class="btn" onclick={() => (c.step = backTo)}>{t('Back')}</button>{/if}<span class="grow"></span>
    {#if nextTo || opts.action}<button class="btn {opts.primary === false ? '' : 'primary'}" disabled={opts.disabled} onclick={() => (opts.action ? opts.action() : (c.step = nextTo!))}>{t(label)}</button>{/if}
  </div>
{/snippet}

<div class="page wizard">
  <div class="backbar" hidden={c.step === 'done'}><button class="btn subtle" onclick={() => (ui.page = noCrew() ? 'home' : 'crew')}><Icon name="back" />{t('Cancel')}</button></div>
  <Title text={t('Create a crew')} style="margin-bottom:.6em" />
  <ol class="steps">{#each STEPS as s, k}<li class={k < stepIndex ? 'done' : k === stepIndex ? 'on' : ''}><span class="n">{k < stepIndex ? '✓' : k + 1}</span>{t(s)}</li>{/each}</ol>

  {#if c.step === 'where'}
    <h2 class="t-sub">{t('Where should the crew’s worlds be stored?')}</h2>
    <p class="muted" style="margin-bottom:1em">{t('Only you need an account there. Your friends need no account: they paste your invite link in the app.')}</p>
    {#each STORES as s}
      <button class="choice" class:on={c.store === s.id} role="radio" aria-checked={c.store === s.id} disabled={s.id !== 'cf'} style={s.id !== 'cf' ? 'opacity:.55' : ''} onclick={() => (c.store = s.id)}>
        <span class="radio"></span><b>{t(s.t)}{#if 'rec' in s}<span class="badge">{t('Recommended')}</span>{:else}<span class="badge soon">{t('Not available yet')}</span>{/if}</b>
        <span class="muted">{t(s.d)}</span><span class="need">{t(s.need)}</span>
      </button>
    {/each}
    {@render foot(null, 'cf-account', 'Next')}
    {#if ui.dev}<p class="smallnote"><button class="linklike" onclick={() => (c.step = 'folder')}>{t('Use a folder instead (for development)')}</button></p>{/if}

  {:else if c.step === 'cf-account'}
    <h2 class="t-sub">{t('1 of 3 · Create a free Cloudflare account')}</h2>
    <p class="muted">{t('Cloudflare will hold your crew’s worlds. The free plan is enough. You only need an e-mail address.')}</p>
    <div class="btns" style="margin-top:1em"><button class="btn primary" onclick={() => openWeb('https://dash.cloudflare.com/sign-up')}><Icon name="ext" />{t('Open Cloudflare sign-up')}</button></div>
    <p class="t-cap" style="margin-top:.8em">{t('Come back here after you’ve confirmed your e-mail address. Already have an account? Choose Next.')}</p>
    {@render foot('where', 'cf-token', 'Next')}

  {:else if c.step === 'cf-token'}
    <h2 class="t-sub">{t('2 of 3 · Create a token for this app')}</h2>
    <p class="muted">{t('The token lets this app set up your crew’s storage. The page opens with the right permissions already filled in.')}</p>
    <ol class="numbered"><li>{t('Sign in to Cloudflare if it asks.')}</li><li>{@html t('At the bottom of the page, choose <b>Continue to summary</b>, then <b>Create token</b>.')}</li><li>{t('Copy the token it shows, then come back here.')}</li></ol>
    <div class="btns" style="margin-top:.8em"><button class="btn primary" onclick={() => openTokenPage()}><Icon name="ext" />{t('Open the token page')}</button></div>
    {@render foot('cf-account', 'cf-paste', 'Next')}

  {:else if c.step === 'cf-paste'}
    <h2 class="t-sub">{t('3 of 3 · Paste the token')}</h2>
    <label class="lbl" for="token">{t('Token from Cloudflare')}</label>
    <div class="field"><input class="input" id="token" type="password" bind:value={ui.create.token} autocomplete="off" aria-describedby="token-d" onkeydown={(e) => { if (e.key === 'Enter' && c.token.trim()) c.step = 'name'; }} /></div>
    <p class="t-cap" id="token-d" style="margin-top:.5em">{t('It stays on this PC, so the app can update your crew’s storage later. Your friends never see it.')}</p>
    {@render foot('cf-token', 'name', 'Next', { disabled: c.token.trim().length === 0 })}

  {:else if c.step === 'name'}
    <h2 class="t-sub">{t('Name your crew')}</h2>
    <label class="lbl" for="crewname">{t('Crew name')}</label>
    <div class="field"><input class="input" id="crewname" bind:value={ui.create.name} maxlength="40" placeholder={t('e.g. Sunday Diggers')} onkeydown={(e) => { if (e.key === 'Enter' && nameOk) void (c.useFolder ? createFolder() : createCloudflare()); }} /></div>
    <p class="t-cap" style="margin-top:.5em">{t('Friends see this name when they paste your invite link.')}</p>
    {@render foot(c.useFolder ? 'folder' : 'cf-paste', null, 'Create a crew', { disabled: !nameOk, action: () => (c.useFolder ? createFolder() : createCloudflare()) })}

  {:else if c.step === 'cf-setup'}
    <h2 class="t-sub">{c.error ? t('Setting up your crew’s storage didn’t finish') : t('Setting up your crew’s storage…')}</h2>
    <div class="progress" role="progressbar" aria-label={t('Setup progress')} aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct} aria-valuetext={t('{p} % done', { p: pct })}><i style="width:{pct}%"></i></div>
    <ul class="checklist">
      {#each CHECK as [id, label, failLabel], k}
        {#if k < doneIdx}<li class="done"><Icon name="checkc" />{t(label)}</li>
        {:else if k === doneIdx && c.error}<li class="failed"><Icon name="warn" />{t(failLabel)}</li>
        {:else if k === doneIdx}<li><span class="spin"></span>{t(label)}</li>
        {:else}<li class="todo"><Icon name="clock" />{t(label)}</li>{/if}
      {/each}
    </ul>
    {#if c.error}
      <div class="infobar err"><Icon name="warn" /><div class="ib-text">{c.error}</div></div>
      <div class="wizfoot"><button class="btn" onclick={() => (c.step = 'cf-paste')}>{t('Back')}</button><span class="grow"></span>
        {#if c.errorToken}
          <button class="btn" onclick={() => openTokenPage()}><Icon name="ext" />{t('Open the token page')}</button>
          <button class="btn primary" onclick={() => (c.step = 'cf-paste')}>{t('Paste another token')}</button>
        {:else}<button class="btn primary" onclick={() => createCloudflare()}>{t('Try again')}</button>{/if}</div>
    {:else}<p class="t-cap">{t('This takes about a minute.')}</p>{/if}

  {:else if c.step === 'folder'}
    <h2 class="t-sub">{t('A folder for the crew (for development)')}</h2>
    <p class="muted">{t('The crew’s worlds are kept in a folder on this PC or on a shared drive. Friends need the same folder.')}</p>
    <label class="lbl" for="folder">{t('Folder')}</label>
    <div class="field"><input class="input" id="folder" bind:value={ui.create.folder} placeholder="C:\DirtTownCrew" /></div>
    {#if c.error}<div class="infobar err" style="margin-top:.8em"><Icon name="warn" /><div class="ib-text">{c.error}</div></div>{/if}
    {@render foot('where', 'name', 'Next', { disabled: c.folder.trim().length === 0 })}

  {:else if c.step === 'done'}
    <div class="infobar ok"><Icon name="checkc" /><div class="ib-text"><b>{t('{crew} is ready.', { crew: newCrew?.name ?? '' })}</b> {t('Worlds are stored in your {s}.', { s: newCrew?.kind === 'folder' ? t('folder') : t('Cloudflare account') })}</div></div>
    <h2 class="t-sub">{t('Invite your friends')}</h2>
    <div class="field" style="margin-top:.6em"><div class="invite">{mask(link)}</div><button class="btn primary" onclick={() => copyInvite(link)}><Icon name="copy" />{t('Copy invite')}</button></div>
    <p class="muted" style="margin-top:.6em">{inviteHowTo()}</p>
    <div class="section"><h3>{t('Share your worlds')}</h3><p class="t-cap">{t('Shared worlds go to every friend in the crew. You can change this later on each world.')}</p>
      {#each names as w (w.world)}
        <div class="setrow"><div class="grow"><b>{w.name}</b><div class="desc">{t('Last played {t}', { t: w.last_played ? fmtAgo(w.last_played.at) : '' })} · {fmtPlay(w.play_ticks)}</div></div>
          <button class="toggle" role="switch" aria-checked={!!c.share[w.world]} onclick={() => (c.share[w.world] = !c.share[w.world])}><span class="tl">{c.share[w.world] ? t('Shared') : t('Private')}</span><span class="track"></span></button></div>
      {/each}</div>
    <div class="wizfoot"><span class="grow"></span><button class="btn primary" onclick={finishCreate}>{t('Done')}</button></div>
  {/if}
</div>

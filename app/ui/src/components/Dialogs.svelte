<script lang="ts">
  import { fmtDay, fmtPlay, gameJustNowRow, gameWords } from '../lib/format';
  import { t } from '../lib/i18n.svelte';
  import { confirmDialog, copyOf, laterUpdate, REPORT_DIALOGS, ui, world } from '../lib/store.svelte';
  import { capFirst, shortName } from '../lib/world';

  // the report dialogs are Reports.svelte's
  const d = $derived(ui.dialog && !REPORT_DIALOGS.includes(ui.dialog.kind) ? ui.dialog : null);
  const app = $derived(ui.app!);
  const gw = $derived(gameWords(app));
  let ok: HTMLButtonElement | undefined = $state();
  let later: HTMLButtonElement | undefined = $state();
  let box: HTMLElement | undefined = $state();
  // Focus: the dialog takes it when it opens, keeps it while it is open, and gives it back to whatever opened it.
  let opener: HTMLElement | null = null;
  let open = false;
  // before the page behind the dialog is made inert, which would take the focus away
  $effect.pre(() => {
    if (d && !open) {
      open = true;
      opener = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
    }
  });
  $effect(() => {
    if (!d && open) {
      open = false;
      const back = opener && opener.isConnected ? opener : (document.getElementById('content') as HTMLElement | null);
      opener = null;
      // after the page has re-rendered, so a button that moved is found again
      queueMicrotask(() => back?.focus({ preventScroll: true }));
    }
  });
  $effect(() => { const b = ok ?? later; if (d && b) b.focus({ preventScroll: true }); });
  const focusable = () => [...(box?.querySelectorAll<HTMLElement>('button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])') ?? [])];
  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Tab' || !box) return;
    const f = focusable();
    if (!f.length) return;
    const first = f[0], last = f[f.length - 1], at = document.activeElement;
    if (!box.contains(at)) { e.preventDefault(); (e.shiftKey ? last : first).focus(); }
    else if (e.shiftKey && at === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && at === last) { e.preventDefault(); first.focus(); }
  }
  const destructive = $derived(!!d && ['unshare', 'remove_world', 'remove', 'leave'].includes(d.kind));
  const crewOf = (id: string) => app.crews.find((c) => c.crew === id);
  const member = (crewId: string, device: string) => crewOf(crewId)?.members.find((m) => m.device === device);
  const colors = ['#9a4f1c', '#5f6b1f', '#46586a', '#8e3b2a', '#86600e', '#4a4a48', '#3f6b4a'];
  const isDrive = (id: string) => ['one_drive', 'dropbox', 'google_drive'].includes(crewOf(id)?.kind ?? '');
</script>

<svelte:window onkeydown={onKey} />

{#if d}
  <div class="smoke">
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="dlg-title" bind:this={box}>
      <div class="dbody">
        {#if d.kind === 'restore'}
          {@const w = world(d.world)}
          {@const v = w?.versions.find((x) => x.id === d.version)}
          <h2 id="dlg-title">{t('Play the version of {d} again?', { d: v ? fmtDay(v.at) : '' })}</h2>
          <p>{t('The app adds it to the game as a new save. Your current world stays as it is, and nothing is overwritten.')}</p>
          {#if w && v}<p class="muted">{t('Afterwards: {s} → {load} → the row “{row}” (play time {p}).', { s: w.site_title, load: gw.load, row: gameJustNowRow(app, w, v.play_ticks), p: fmtPlay(v.play_ticks) })}</p>{/if}
        {:else if d.kind === 'unshare'}
          <h2 id="dlg-title">{t('Stop sharing {w}?', { w: world(d.world)?.name ?? '' })}</h2>
          <p>{t('Friends keep the copy they have but get no newer saves from you. The world stays in your game.')}</p>
        {:else if d.kind === 'remove_world'}
          {@const w = world(d.world)}
          <h2 id="dlg-title">{t('Remove {w} from the list?', { w: w?.name ?? '' })}</h2>
          <p>{w?.shared ? t('The world disappears from this app’s list and is no longer shared from this PC. The game’s backups and the crew’s copies are not touched.') : t('The world disappears from this app’s list. The game’s backups are not touched.')}</p>
          <p class="muted">{t('This only affects this PC.')}</p>
        {:else if d.kind === 'renew'}
          <h2 id="dlg-title">{t('Make a new invite link?')}</h2>
          {#if isDrive(d.crew)}<p>{t('The current link stops working at once. With OneDrive the link carries access to your folder, so everyone in the crew has to paste the new link in the app once to keep sharing.')}</p>
          {:else}<p>{t('The current link stops working at once. Everyone who already joined stays in the crew and keeps sharing.')}</p><p class="muted">{t('Do this if the link reached someone who shouldn’t have it.')}</p>{/if}
        {:else if d.kind === 'remove'}
          {@const m = member(d.crew, d.device)}
          <h2 id="dlg-title">{t('Remove {n} from the crew?', { n: m?.name ?? '' })}</h2>
          <p>{t('{n}’s PC can no longer send or receive the crew’s worlds. Worlds already on it stay there.', { n: m?.name ?? '' })}</p><p class="muted">{t('To come back, {n} needs a new invite from you.', { n: m?.name ?? '' })}</p>
        {:else if d.kind === 'make_manager'}
          {@const m = member(d.crew, d.device)}
          <h2 id="dlg-title">{t('Make {n} a manager?', { n: m?.name ?? '' })}</h2>
          <p>{t('Managers can remove members, make a new invite link and make others managers. With more than one manager, the crew keeps working if one of their PCs is lost.')}</p>
        {:else if d.kind === 'step_down'}
          <h2 id="dlg-title">{t('Step down as manager?')}</h2>
          <p>{t('You can no longer remove members or make a new invite link. The other managers keep the crew running.')}</p>
        {:else if d.kind === 'takeover'}
          {@const w = world(d.world)}
          {@const n = w?.state.kind === 'stopped_responding' ? w.state.name : ''}
          <h2 id="dlg-title">{t('Take over {w}?', { w: w?.name ?? '' })}</h2>
          <p>{t('Do this only if {n} isn’t playing any more. You continue from {n}’s last save; anything played after it stays on {n}’s PC.', { n })}</p><p class="muted">{t('If that PC comes back and sends newer play, the crew gets two versions and picks one. Nothing is lost.')}</p>
        {:else if d.kind === 'fork_switch'}
          {@const cp = (() => { const w = world(d.world); return w ? copyOf(w) : undefined; })()}
          <h2 id="dlg-title">{t('Continue with {n}’s version instead?', { n: cp?.by ?? '' })}</h2>
          <p>{t('Everyone in the crew gets {n}’s version as the one that continues. The version the crew plays now is kept as a copy.', { n: cp?.by ?? '' })}</p>
        {:else if d.kind === 'leave'}
          <h2 id="dlg-title">{t('Leave {crew}?', { crew: crewOf(d.crew)?.name ?? '' })}</h2>
          <p>{t('This PC stops sending and receiving the crew’s worlds. The worlds stay in your game.')}</p>
        {:else if d.kind === 'join'}
          <h2 id="dlg-title">{t('Join {n}’s crew?', { n: d.preview.members[0] ?? d.preview.crew_name })}</h2>
          <div class="card" style="display:flex;gap:.9em;align-items:center;margin-bottom:.8em;flex-wrap:wrap">
            <span style="display:flex">{#each d.preview.members.slice(0, 6) as m, i}<span class="avatar" style="background:{colors[i % colors.length]};margin-left:{i ? '-.5em' : '0'};border:2px solid var(--card)">{m[0]}</span>{/each}</span>
            <div><b>{d.preview.crew_name}</b><div class="t-cap">{t('{c} members', { c: d.preview.members.length })} · {t('{c} worlds', { c: d.preview.worlds })}</div></div></div>
          <p>{t('The crew’s worlds arrive in your game, and your saves of them go back to the crew. You don’t need an account.')}</p>
          <p class="muted">{t('Your own worlds stay private until you share them.')}</p>
        {:else if d.kind === 'update_ready'}
          <h2 id="dlg-title">{t('Dirt Town Sync {v} is ready', { v: d.version })}</h2>
          {#if ui.update?.waiting}<p aria-live="polite" class="wait"><span class="spin" aria-hidden="true"></span><span>{t('The app restarts as soon as your shared world is closed and nothing is being sent or received.')}</span></p>
          {:else}<p>{t('Restart now to install it. Your worlds and crews stay as they are.')}</p>{/if}
        {/if}
      </div>
      <div class="dfoot">
        {#if !(d.kind === 'update_ready' && ui.update?.waiting)}
        <button class="btn primary" class:danger={destructive} bind:this={ok} id="dlg-ok" onclick={confirmDialog}>
          {#if d.kind === 'restore'}{t('Add as new save')}{:else if d.kind === 'unshare'}{t('Stop sharing')}{:else if d.kind === 'remove_world'}{t('Remove from list')}{:else if d.kind === 'renew'}{t('Make a new link')}
          {:else if d.kind === 'remove'}{t('Remove')}{:else if d.kind === 'make_manager'}{t('Make manager')}{:else if d.kind === 'step_down'}{t('Step down')}
          {:else if d.kind === 'takeover'}{t('Take over')}{:else if d.kind === 'fork_switch'}{t('Continue with this version')}{:else if d.kind === 'leave'}{t('Leave crew')}{:else if d.kind === 'update_ready'}{t('Restart now')}{:else}{t('Join crew')}{/if}
        </button>
        {/if}
        <button class="btn" bind:this={later} onclick={() => (d.kind === 'update_ready' && !ui.update?.waiting ? laterUpdate() : (ui.dialog = null))}>{d.kind === 'update_ready' ? (ui.update?.waiting ? t('Close') : t('Later')) : t('Cancel')}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .wait { display: flex; gap: .6em; align-items: flex-start; }
  .wait .spin { flex: none; margin-top: .15em; }
</style>

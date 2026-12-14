<script lang="ts">
  // "Report a problem or idea", the question after a crash, and the privacy text: the three report dialogs.
  import privacyText from '../../../../PRIVACY.md?raw';
  import privacyTextDe from '../../../../PRIVACY.de.md?raw';
  import { i18n, t } from '../lib/i18n.svelte';
  import { answerCrash, copyReport, openPrivacy, sendReport, ui } from '../lib/store.svelte';

  const d = $derived(ui.dialog && (ui.dialog.kind === 'report' || ui.dialog.kind === 'crash' || ui.dialog.kind === 'privacy') ? ui.dialog : null);
  const r = ui.report;
  const canSend = $derived(ui.reportInfo?.can_send ?? false);

  let box: HTMLElement | undefined = $state();
  let opener: HTMLElement | null = null;
  let open = false;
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
      queueMicrotask(() => back?.focus({ preventScroll: true }));
    }
  });
  // the first field or button takes the focus whenever the dialog's content changes
  $effect(() => {
    void d?.kind; void r.sent; void ui.crashSent;
    if (box) queueMicrotask(() => box?.querySelector<HTMLElement>('[data-first]')?.focus({ preventScroll: true }));
  });
  // after a failed send the focus goes to "Try again"
  $effect(() => { if (r.error && d?.kind === 'report') queueMicrotask(() => document.getElementById('report-send')?.focus({ preventScroll: true })); });
  // Problem / Idea: one Tab stop, the arrow keys move and choose
  function segKey(e: KeyboardEvent) {
    const k = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!k) return;
    e.preventDefault();
    r.kind = r.kind === 'problem' ? 'idea' : 'problem';
    queueMicrotask(() => (e.currentTarget as HTMLElement).querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
  }
  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Tab' || !box || !d) return;
    const f = [...box.querySelectorAll<HTMLElement>('button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])')];
    if (!f.length) return;
    const first = f[0], last = f[f.length - 1], at = document.activeElement;
    if (!box.contains(at)) { e.preventDefault(); (e.shiftKey ? last : first).focus(); }
    else if (e.shiftKey && at === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && at === last) { e.preventDefault(); first.focus(); }
  }

  /** PRIVACY.md as the dialog shows it: setext headings, paragraphs, lists. */
  type Block = { h?: string; title?: string; p?: string; li?: string[] };
  function blocks(md: string): Block[] {
    const out: Block[] = [];
    const paras = md.replace(/\r/g, '').split(/\n\s*\n/);
    for (const para of paras) {
      const lines = para.split('\n');
      if (lines.length === 2 && /^=+$/.test(lines[1].trim())) { out.push({ title: lines[0].trim() }); continue; }
      if (lines.length === 2 && /^-+$/.test(lines[1].trim())) { out.push({ h: lines[0].trim() }); continue; }
      if (lines[0].startsWith('- ')) {
        const items: string[] = [];
        for (const l of lines) { if (l.startsWith('- ')) items.push(l.slice(2)); else if (items.length) items[items.length - 1] += ' ' + l.trim(); }
        out.push({ li: items });
        continue;
      }
      const p = lines.map((l) => l.trim()).join(' ').trim();
      if (p) out.push({ p });
    }
    return out;
  }
  const privacyEn = blocks(privacyText);
  const privacyDe = blocks(privacyTextDe);
  const privacy = $derived(i18n.lang === 'de' ? privacyDe : privacyEn);
  const placeholder = $derived(r.kind === 'problem' ? t('What happened, and what did you expect?') : t('What would help, and when would you use it?'));
</script>

<svelte:window onkeydown={onKey} />

{#if d}
  <div class="smoke">
    <div class="dialog wide" role="dialog" aria-modal="true" aria-labelledby="rdlg-title" bind:this={box}>
      {#if d.kind === 'report' && r.sent}
        <div class="dbody">
          <h2 id="rdlg-title">{t('Thank you')}</h2>
          <p>{t('Your report is sent. Quote its ID if you write about it or want it deleted:')}</p>
          <p class="t-cap idl">{t('Report ID')}</p>
          <p class="rid">{r.sent}</p>
        </div>
        <div class="dfoot"><button class="btn primary" data-first onclick={() => (ui.dialog = null)}>{t('Close')}</button></div>
      {:else if d.kind === 'report'}
        <div class="dbody scroll">
          <h2 id="rdlg-title">{t('Report a problem or idea')}</h2>
          <div class="seg" role="radiogroup" aria-label={t('Kind of report')} tabindex="-1" onkeydown={segKey}>
            <button role="radio" tabindex={r.kind === 'problem' ? 0 : -1} aria-checked={r.kind === 'problem'} class:on={r.kind === 'problem'} onclick={() => (r.kind = 'problem')}>{t('Problem')}</button>
            <button role="radio" tabindex={r.kind === 'idea' ? 0 : -1} aria-checked={r.kind === 'idea'} class:on={r.kind === 'idea'} onclick={() => (r.kind = 'idea')}>{t('Idea')}</button>
          </div>
          <label class="lbl" for="report-text">{r.kind === 'problem' ? t('What went wrong?') : t('Your idea')}</label>
          <textarea id="report-text" class="input area" data-first bind:value={r.text} maxlength="4000" rows="5" {placeholder}></textarea>
          <label class="lbl" for="report-contact">{t('Contact (optional)')}</label>
          <input id="report-contact" class="input" bind:value={r.contact} maxlength="120" placeholder={t('Email or Discord name, if you’d like an answer')} />
          <label class="chk"><input type="checkbox" bind:checked={r.include} /> {t('Include diagnostics')}</label>
          {#if r.include}
            <p class="t-cap">{t('Versions, settings and the app’s recent log, with names, paths and IDs taken out. This is exactly what is sent with your text:')}</p>
            <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrolling box must take the keyboard focus) -->
            <pre class="diag" tabindex="0" aria-label={t('Diagnostics')}>{r.diagnostics || t('Collecting…')}</pre>
            {#if i18n.lang === 'de'}<p class="t-cap">{t('The text above is in English so that the developer can read it.')}</p>{/if}
          {/if}
          <p class="t-cap where">{t('Goes to the person who makes Dirt Town Sync.')} <button class="btn link inline" onclick={openPrivacy}>{t('Privacy')}</button></p>
          {#if canSend && !r.text.trim()}<p class="t-cap" id="report-need">{t('Write a few words to send your report.')}</p>{/if}
          {#if !canSend}
            <p class="err-text">{t('Reporting isn’t set up in this build. Copy the report and send it to whoever gave you Dirt Town Sync.')}</p>
          {:else if r.error}
            <p class="err-text" role="alert">{r.error} {t('Your text is kept.')}</p>
          {/if}
        </div>
        <div class="dfoot">
          {#if !canSend || r.error}<button class="btn" onclick={copyReport}>{t('Copy report')}</button>{/if}
          <button class="btn primary" id="report-send" disabled={!canSend || !r.text.trim()} aria-disabled={r.busy} aria-describedby={canSend && !r.text.trim() ? 'report-need' : undefined} onclick={sendReport}>{r.busy ? t('Sending…') : r.error ? t('Try again') : t('Send')}</button>
          <button class="btn" onclick={() => (ui.dialog = null)}>{t('Cancel')}</button>
        </div>
      {:else if d.kind === 'crash'}
        <div class="dbody scroll">
          {#if ui.crashSent}
            <h2 id="rdlg-title">{t('Thank you')}</h2>
            <p>{t('Your crash report is sent. Quote its ID if you write about it or want it deleted:')}</p>
            <p class="t-cap idl">{t('Report ID')}</p>
            <p class="rid">{ui.crashSent.join(', ')}</p>
          {:else}
          <h2 id="rdlg-title">{t('Send a crash report?')}</h2>
          <p>{d.question.fatal ? t('Dirt Town Sync stopped unexpectedly last time.') : t('Dirt Town Sync ran into an error last time.')} {t('It helps to fix the problem. This is exactly what is sent:')}</p>
          <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrolling box must take the keyboard focus) -->
          <pre class="diag" tabindex="0" aria-label={t('Crash report')}>{d.question.text}</pre>
          {#if i18n.lang === 'de'}<p class="t-cap">{t('The text above is in English so that the developer can read it.')}</p>{/if}
          <p class="t-cap where">{t('Goes to the person who makes Dirt Town Sync. You can change this in Settings, under Crash reports.')} <button class="btn link inline" onclick={openPrivacy}>{t('Privacy')}</button></p>
          {/if}
        </div>
        <div class="dfoot">
          {#if ui.crashSent}
            <button class="btn primary" data-first onclick={() => { ui.dialog = null; ui.crashSent = null; }}>{t('Close')}</button>
          {:else}
            <button class="btn primary" data-first aria-disabled={ui.crashBusy} onclick={() => answerCrash(true)}>{ui.crashBusy ? t('Sending…') : t('Send')}</button>
            <button class="btn" aria-disabled={ui.crashBusy} onclick={() => answerCrash(false)}>{t('Don’t send')}</button>
          {/if}
        </div>
      {:else if d.kind === 'privacy'}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrolling box must take the keyboard focus) -->
        <div class="dbody scroll privacy" lang={i18n.lang} tabindex="0" aria-labelledby="rdlg-title">
          {#each privacy as b, i}
            {#if b.title}<h2 id={i === 0 ? 'rdlg-title' : undefined}>{t('Privacy')}</h2>
            {:else if b.h}<h3>{b.h}</h3>
            {:else if b.li}<ul>{#each b.li as li}<li>{li}</li>{/each}</ul>
            {:else}<p>{b.p}</p>{/if}
          {/each}
        </div>
        <div class="dfoot"><button class="btn primary" data-first onclick={() => (ui.dialog = d.back)}>{d.back ? t('Back') : t('Close')}</button></div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .dialog.wide { width: min(44em, 100%); display: flex; flex-direction: column; max-height: calc(100vh - 4em); }
  .dbody.scroll { overflow: auto; min-height: 0; }
  .lbl { display: block; font-weight: 600; margin: .9em 0 .3em; }
  .area { width: 100%; resize: vertical; min-height: 6em; font: inherit; display: block; }
  .dbody .input { width: 100%; }
  .seg { display: inline-flex; border: 1px solid var(--ctrl-stroke); border-radius: 4px; overflow: hidden; }
  .seg button { min-height: 2.3em; padding: .3em 1.2em; border: 0; background: var(--ctrl); color: var(--text); font: inherit; cursor: pointer; }
  .seg button + button { border-left: 1px solid var(--ctrl-stroke); }
  .seg button.on { background: var(--accent); color: var(--on-accent); }
  .chk { display: flex; align-items: center; gap: .5em; margin: 1em 0 .3em; font-weight: 600; }
  .chk input { width: 1.1em; height: 1.1em; accent-color: var(--accent); }
  .diag { max-height: 13em; overflow: auto; background: var(--card2); border: 1px solid var(--stroke); border-radius: 4px; padding: .6em .8em;
    font: .8em/1.45 ui-monospace, Consolas, monospace; white-space: pre-wrap; overflow-wrap: anywhere; margin: .4em 0 0; }
  .where { margin-top: .9em; }
  .idl { margin: .6em 0 0; }
  .btn[aria-disabled='true'] { opacity: .4; cursor: default; }
  .btn.link.inline { min-height: 0; padding: 0 .2em; }
  .rid { font: 600 1.3em ui-monospace, Consolas, monospace; letter-spacing: .08em; margin-top: .1em; }
  .privacy h3 { margin: 1.1em 0 .35em; }
  .privacy p, .privacy li { margin: .35em 0; }
  .privacy ul { padding-left: 1.3em; }
</style>

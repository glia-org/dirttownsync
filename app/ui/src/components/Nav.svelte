<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { crew, go, noCrew, openReport, ui, wclass, worlds } from '../lib/store.svelte';
  import Icon from './Icon.svelte';
  const onW = $derived(['home', 'detail', 'fork'].includes(ui.page));
  const onC = $derived(['crew', 'create'].includes(ui.page));
  const canSend = $derived(ui.reportInfo?.can_send ?? false);
  const why = $derived(t('Reporting isn’t set up in this build. Copy the report and send it to whoever gave you Dirt Town Sync.'));
  function feedback() { if (canSend) void openReport(); }
</script>

{#snippet fb()}
  <button class="navitem fb" aria-disabled={!canSend} aria-describedby={canSend ? undefined : 'fb-why'} title={canSend ? undefined : why} onclick={feedback}><Icon name="feedback" /><span>{t('Send feedback')}</span>
    {#if !canSend}<span class="navtip" id="fb-why" role="tooltip">{why}</span>{/if}</button>
{/snippet}

{#if wclass() === 'w-narrow'}
  <nav class="tabs" aria-label={t('Sections')}>
    <button class="navitem" class:on={onW} onclick={() => go('home')}><Icon name="worlds" /><span>{t('Worlds')}</span></button>
    <button class="navitem" class:on={onC} onclick={() => go('crew')}><Icon name="crew" /><span>{t('Crew')}</span></button>
    {@render fb()}
    <button class="navitem" class:on={ui.page === 'settings'} onclick={() => go('settings')}><Icon name="settings" /><span>{t('Settings')}</span></button>
  </nav>
{:else}
  <nav class="nav" aria-label={t('Sections')}>
    <button class="navitem" class:on={onW} onclick={() => go('home')}><Icon name="worlds" /><span>{t('Worlds')}</span><span class="cnt">{worlds().length}</span></button>
    <button class="navitem" class:on={onC} onclick={() => go('crew')}><Icon name="crew" /><span>{t('Crew')}</span></button>
    <div class="navcrew">{noCrew() ? t('No crew yet') : crew()?.name}</div>
    <div class="grow"></div>
    {@render fb()}
    <button class="navitem" class:on={ui.page === 'settings'} onclick={() => go('settings')}><Icon name="settings" /><span>{t('Settings')}</span></button>
  </nav>
{/if}

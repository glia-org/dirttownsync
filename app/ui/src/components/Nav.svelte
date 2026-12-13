<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { crew, go, noCrew, ui, wclass, worlds } from '../lib/store.svelte';
  import Icon from './Icon.svelte';
  const onW = $derived(['home', 'detail', 'fork'].includes(ui.page));
  const onC = $derived(['crew', 'create'].includes(ui.page));
</script>

{#if wclass() === 'w-narrow'}
  <nav class="tabs" aria-label={t('Sections')}>
    <button class="navitem" class:on={onW} onclick={() => go('home')}><Icon name="worlds" /><span>{t('Worlds')}</span></button>
    <button class="navitem" class:on={onC} onclick={() => go('crew')}><Icon name="crew" /><span>{t('Crew')}</span></button>
    <button class="navitem" class:on={ui.page === 'settings'} onclick={() => go('settings')}><Icon name="settings" /><span>{t('Settings')}</span></button>
  </nav>
{:else}
  <nav class="nav" aria-label={t('Sections')}>
    <button class="navitem" class:on={onW} onclick={() => go('home')}><Icon name="worlds" /><span>{t('Worlds')}</span><span class="cnt">{worlds().length}</span></button>
    <button class="navitem" class:on={onC} onclick={() => go('crew')}><Icon name="crew" /><span>{t('Crew')}</span></button>
    <div class="navcrew">{noCrew() ? t('No crew yet') : crew()?.name}</div>
    <div class="grow"></div>
    <button class="navitem" class:on={ui.page === 'settings'} onclick={() => go('settings')}><Icon name="settings" /><span>{t('Settings')}</span></button>
  </nav>
{/if}

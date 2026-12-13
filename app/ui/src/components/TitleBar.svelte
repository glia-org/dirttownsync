<script lang="ts">
  import { inTauri } from '../lib/api';
  import { t } from '../lib/i18n.svelte';
  import AppIcon from './AppIcon.svelte';
  import Icon from './Icon.svelte';

  let { inert = false }: { inert?: boolean } = $props();

  async function win(action: 'minimize' | 'toggleMaximize' | 'close') {
    if (!inTauri) return;
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    const w = getCurrentWindow();
    if (action === 'minimize') await w.minimize();
    else if (action === 'toggleMaximize') await w.toggleMaximize();
    else await w.close();
  }
</script>

<div class="titlebar" {inert} data-tauri-drag-region ondblclick={() => win('toggleMaximize')} role="presentation">
  <span class="appicon" data-tauri-drag-region><AppIcon /></span>
  <span class="tb-title" data-tauri-drag-region>Dirt Town Sync</span>
  <span class="caption">
    <button type="button" aria-label={t('Minimize')} onclick={() => win('minimize')}><Icon name="winmin" /></button>
    <button type="button" aria-label={t('Maximize')} onclick={() => win('toggleMaximize')}><Icon name="winmax" /></button>
    <button type="button" class="x" aria-label={t('Close')} onclick={() => win('close')}><Icon name="winclose" /></button>
  </span>
</div>

<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { closeToast, selectWorld, ui } from '../lib/store.svelte';
  import AppIcon from './AppIcon.svelte';
  import Icon from './Icon.svelte';
</script>

{#if ui.toast}
  <div class="toast" role="status">
    <div class="tapp">
      <span class="appicon"><AppIcon /></span><span class="grow">Dirt Town Sync</span>
      <button type="button" aria-label={t('Close notification')} onclick={closeToast}><Icon name="close" /></button>
    </div>
    <div class="ttitle" class:err-text={ui.toast.error}>{ui.toast.title}</div>
    {#if ui.toast.body}<div class="muted">{ui.toast.body}</div>{/if}
    {#if ui.toast.world}
      <div class="btns"><button class="btn" onclick={() => selectWorld(ui.toast!.world!)}>{t('Show world')}</button></div>
    {/if}
  </div>
{/if}

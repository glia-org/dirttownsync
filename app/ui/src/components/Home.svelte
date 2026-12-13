<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { crew, go, selected, ui, useSplit } from '../lib/store.svelte';
  import Bars from './Bars.svelte';
  import Clipboard from './Clipboard.svelte';
  import Detail from './Detail.svelte';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';
  import WorldList from './WorldList.svelte';

  const c = $derived(crew());
  const diffs = $derived(ui.app!.crews.reduce((n, x) => n + x.differences.length, 0));
</script>

{#snippet head()}
  <div class="pagehead"><div class="grow"><Title text={t('Worlds')} />
    <div class="t-cap">{c && !c.me_manager && ui.app!.worlds.length > 0 && ui.app!.worlds.every((w) => w.shared) ? t('Shared by {c}', { c: c.name }) : t('On this PC and shared with {c}', { c: c?.name })}</div></div>
    <button class="btn subtle" onclick={() => go('crew')}>
      {#if diffs === 0}<span class="chip k-ok"><Icon name="check" />{t('Ready to play together')}</span>
      {:else}<span class="chip k-wait"><Icon name="warn" />{diffs === 1 ? t('1 difference in game or mods') : t('{c} differences in game or mods', { c: diffs })}</span><Icon name="chev" cls="chev" />{/if}
    </button>
  </div>
{/snippet}

{#if useSplit()}
  {@const sel = selected()}
  <div class="home split">
    <div class="listcol"><div class="page">{@render head()}<Bars /><WorldList /></div></div>
    <div class="detailcol" id="detailcol"><Clipboard>{#if sel}<Detail inSplit={true} />{/if}</Clipboard></div>
  </div>
{:else}
  <div class="page homepage">{@render head()}<Bars /><WorldList /></div>
{/if}

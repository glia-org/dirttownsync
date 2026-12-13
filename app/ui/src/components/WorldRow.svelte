<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { hintLine, chipOf, metaText, needsAttention } from '../lib/world';
  import { me, selectWorld, selected, ui, useSplit } from '../lib/store.svelte';
  import type { WorldView } from '../lib/types';
  import Chip from './Chip.svelte';
  import Icon from './Icon.svelte';
  import Truck from './Truck.svelte';
  let { w }: { w: WorldView } = $props();
  const chip = $derived(chipOf(w, !!ui.app!.crews.find((c) => c.crew === w.crew)?.offline));
  const on = $derived(useSplit() && selected()?.world === w.world);
  const noCrewYet = $derived(ui.app!.crews.length === 0);
  function open() {
    if (w.state.kind === 'two_versions') { ui.sel = w.world; ui.page = 'fork'; } else selectWorld(w.world);
  }
</script>

<button class="wrow k-{chip.k}" class:on class:att={needsAttention(w)} id="row-{w.world}" onclick={open}>
  {#if w.name}<span class="wname">{w.name}</span>{:else}<span class="wname placeholder">{t('Name this world')}</span>{/if}
  <span class="wright">
    {#if chip.arriving && chip.p != null}<span class="arrive"><Truck p={chip.p} /><Chip {chip} /></span>{:else}<Chip {chip} />{/if}
    {#if !noCrewYet}
      {#if w.shared}<span class="shared"><Icon name="crew" />{t('Shared')}</span>{:else}<span class="shared"><Icon name="pc" />{t('Private')}</span>{/if}
    {/if}
  </span>
  <span class="wmeta">{#if chip.detail && chip.k !== 'play'}<span class="wdetail">{chip.detail}</span>{' · '}{/if}{metaText(w, me())}</span>
  {#if w.state.kind !== 'deleted_in_game'}<span class="whint"><Icon name="map" />{hintLine(w, ui.app!)}</span>{/if}
</button>

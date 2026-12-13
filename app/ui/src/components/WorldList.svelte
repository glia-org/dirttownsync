<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { bySite } from '../lib/world';
  import { worlds } from '../lib/store.svelte';
  import Icon from './Icon.svelte';
  import WorldRow from './WorldRow.svelte';
</script>

{#each bySite(worlds()) as s (s.site)}
  <section class="site">
    <div class="sitehead"><h3><Icon name="peg" cls="peg" /><span>{s.title}</span></h3><span class="t-cap">{s.worlds.length === 1 ? t('1 world') : t('{c} worlds', { c: s.worlds.length })}</span></div>
    <div class="wlist">{#each s.worlds as w (w.world)}<WorldRow {w} />{/each}</div>
  </section>
{/each}

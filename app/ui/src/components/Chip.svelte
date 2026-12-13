<script lang="ts">
  import type { Chip } from '../lib/world';
  import Icon from './Icon.svelte';
  let { chip }: { chip: Chip } = $props();
</script>

<span class="chip k-{chip.k}">{#if chip.live}<span class="dot live"></span>{:else}<Icon name={chip.icon} />{/if}{chip.text}{#if chip.p != null && chip.p > 0}{' '}<span class="meter"><i style="width:{chip.p}%"></i></span>{/if}</span>

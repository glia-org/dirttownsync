<script lang="ts">
  import { IP } from '../lib/icons';
  let { name, cls = '' }: { name: string; cls?: string } = $props();
</script>

<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class={cls || undefined}>{@html IP[name] ?? ''}</svg>

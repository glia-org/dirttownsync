<script lang="ts">
  import { IP } from '../lib/icons';
  let { name, cls = '' }: { name: string; cls?: string } = $props();
</script>

<svg class="ic {cls}" viewBox="0 0 256 256" fill="currentColor" aria-hidden="true">{@html IP[name] ?? ''}</svg>

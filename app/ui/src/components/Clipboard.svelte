<script lang="ts">
  import type { Snippet } from 'svelte';
  let { children }: { children: Snippet } = $props();
</script>

<!-- The details sheet on a clipboard: the board and the metal clip stay put, only the sheet scrolls. -->
<div class="boardwrap">
  <div class="clipboard">
    <svg class="clip" viewBox="0 0 120 40" aria-hidden="true" focusable="false">
      <defs>
        <linearGradient id="clipplate" x1="0" y1="0" x2="0" y2="1"><stop offset="0" style="stop-color: var(--clip-hi)" /><stop offset=".55" style="stop-color: var(--clip-mid)" /><stop offset="1" style="stop-color: var(--clip-lo)" /></linearGradient>
        <linearGradient id="cliparch" x1="0" y1="0" x2="0" y2="1"><stop offset="0" style="stop-color: var(--clip-mid)" /><stop offset="1" style="stop-color: var(--clip-lo)" /></linearGradient>
      </defs>
      <rect x="2" y="14" width="116" height="24" rx="4" fill="url(#clipplate)" style="stroke: var(--clip-edge)" stroke-width="1" />
      <path d="M26 15V12a8 8 0 0 1 8-8h52a8 8 0 0 1 8 8v3z" fill="url(#cliparch)" style="stroke: var(--clip-edge)" stroke-width="1" />
      <rect x="44" y="9" width="32" height="6" rx="3" style="fill: var(--clip-slot)" />
      <path d="M5 16.5h110" style="stroke: var(--clip-shine)" stroke-width="1" stroke-linecap="round" />
      <circle cx="13" cy="27" r="3" style="fill: var(--clip-mid); stroke: var(--clip-edge)" stroke-width=".8" /><circle cx="107" cy="27" r="3" style="fill: var(--clip-mid); stroke: var(--clip-edge)" stroke-width=".8" />
      <circle cx="12.3" cy="26.3" r="1" style="fill: var(--clip-shine)" /><circle cx="106.3" cy="26.3" r="1" style="fill: var(--clip-shine)" />
    </svg>
    <div class="sheet">{@render children()}</div>
  </div>
</div>

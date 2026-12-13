<script lang="ts">
  // Stencil heading: letters with a closed or joined shape get the bridge gaps a stencil leaves (the text stays text).
  let { text, style = '' }: { text: string; style?: string } = $props();
  const M = 'OQCGAUS0689ÖÜÄ', L = 'BDEFPRKH';
  const kind = (ch: string) => { const u = ch.toUpperCase(); return M.includes(u) ? 'm' : L.includes(u) ? 'l' : ''; };
</script>

<h1 class="t-title" aria-label={text} {style}>{#each [...text] as ch}{#if kind(ch)}<span class="sc sc-{kind(ch)}">{ch}</span>{:else}{ch}{/if}{/each}</h1>

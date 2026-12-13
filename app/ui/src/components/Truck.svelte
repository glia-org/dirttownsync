<script lang="ts">
  // A dump truck whose bed fills with the share received (the arriving world's chip).
  let { p }: { p: number } = $props();
  const top = $derived(15 - (8 * Math.max(0, Math.min(100, p))) / 100);
</script>

<svg class="truck" viewBox="0 0 40 24" aria-hidden="true"><path class="tload" d="M4 {top.toFixed(1)}H23L22 15H5z" /><path class="tbed" d="M2.5 5.5H24.5L22.5 15.5H4.5z" /><path class="tcab" d="M25.5 8.5h6.5l3.5 4v4.5h-10z" /><path class="twin" d="M27.5 10h4l2 2.6h-6z" /><path class="tchassis" d="M2.5 17.5h34" /><circle class="twheel" cx="9" cy="19.5" r="2.7" /><circle class="twheel" cx="31" cy="19.5" r="2.7" /><circle class="clod c1" cx="9" cy="1.5" r="1.3" /><circle class="clod c2" cx="14" cy="1.5" r="1.1" /><circle class="clod c3" cx="19" cy="1.5" r="1.3" /></svg>

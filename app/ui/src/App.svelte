<script lang="ts">
  import { ui, wclass, back } from './lib/store.svelte';
  import TitleBar from './components/TitleBar.svelte';
  import Nav from './components/Nav.svelte';
  import Clipboard from './components/Clipboard.svelte';
  import Home from './components/Home.svelte';
  import Detail from './components/Detail.svelte';
  import Crew from './components/Crew.svelte';
  import Create from './components/Create.svelte';
  import Settings from './components/Settings.svelte';
  import Fork from './components/Fork.svelte';
  import First from './components/First.svelte';
  import Dialogs from './components/Dialogs.svelte';
  import Reports from './components/Reports.svelte';
  import ToastView from './components/ToastView.svelte';
  import { noCrew } from './lib/store.svelte';

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape' && (ui.dialog || ui.rename || ui.toast)) { e.preventDefault(); back(); }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if ui.app}
  <div class="win app cx allin {ui.dark ? 'dark' : ''} {wclass()}" id="app" style="--fs:14px">
    <TitleBar inert={!!ui.dialog} />
    <div class="body" inert={!!ui.dialog}>
      <Nav />
      <main class="content" id="content" tabindex="-1">
        {#if ui.page === 'home'}
          {#if noCrew()}<First />{:else}<Home />{/if}
        {:else if ui.page === 'detail'}
          <Clipboard><Detail inSplit={false} /></Clipboard>
        {:else if ui.page === 'crew'}
          {#if noCrew()}<First crewTab />{:else}<Crew />{/if}
        {:else if ui.page === 'create'}
          <Create />
        {:else if ui.page === 'settings'}
          <Settings />
        {:else if ui.page === 'fork'}
          <Fork />
        {/if}
      </main>
    </div>
    <Dialogs />
    <Reports />
    <ToastView />
  </div>
{/if}

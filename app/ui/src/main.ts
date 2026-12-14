import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { api, inTauri } from './lib/api';
import { applyPatch, init, ui } from './lib/store.svelte';
import { i18n } from './lib/i18n.svelte';

async function start() {
  const q = new URLSearchParams(location.search);
  let patch: Record<string, any> | undefined;
  if (!inTauri) {
    // Browser preview: the same mock data as the app, in the prototype's screens (?show=home&lang=de&theme=dark&frame=narrow).
    const { initBridge } = await import('./lib/bridge');
    patch = initBridge(q.get('show'));
  }
  if (inTauri) {
    // Uncaught errors in the window become crash records (Settings → Crash reports decides whether they are sent).
    const record = (message: string, stack: string) => { void api.recordUiError(message, stack).catch(() => {}); };
    window.addEventListener('error', (e) => record(e.error instanceof Error ? `${e.error.name}: ${e.error.message}` : String(e.message), e.error instanceof Error ? e.error.stack ?? '' : `${e.filename}:${e.lineno}:${e.colno}`));
    window.addEventListener('unhandledrejection', (e) => {
      const r = e.reason;
      record(r instanceof Error ? `${r.name}: ${r.message}` : `Unhandled rejection: ${typeof r === 'string' ? r : JSON.stringify(r)}`, r instanceof Error ? r.stack ?? '' : '');
    });
  }
  await init(patch);
  if (!inTauri) {
    const lang = q.get('lang');
    if ((lang === 'en' || lang === 'de') && ui.app) { ui.app.settings.language = lang; i18n.lang = lang; }
    const theme = q.get('theme');
    if (theme === 'dark' || theme === 'light') ui.dark = theme === 'dark';
    const frame = q.get('frame');
    if (frame === 'narrow') document.getElementById('root')!.style.width = '500px';
    if (patch) applyPatch({});
  }
  mount(App, { target: document.getElementById('root')! });
}
void start();

<script lang="ts">
  import { fmtPlay, fmtWhen, names } from '../lib/format';
  import { i18n, t } from '../lib/i18n.svelte';
  import { back, chooseHead, me, selected } from '../lib/store.svelte';
  import Icon from './Icon.svelte';
  import Title from './Title.svelte';

  const w = $derived(selected());
  const heads = $derived(w?.fork?.heads ?? []);
  const colors = ['#46586a', '#5f6b1f', '#9a4f1c', '#8e3b2a', '#86600e'];
  const ids = $derived(new Set(heads.map((h) => h.id)));
  /** The newest version both heads started from: the newest version that is not a head. */
  const base = $derived(w?.versions.filter((v) => !ids.has(v.id)).sort((a, b) => b.at.localeCompare(a.at))[0]);
  const ver = (id: string) => w?.versions.find((v) => v.id === id);
  const copyName = (n: string) => t('{w} ({n}’s copy)', { w: w?.name ?? '', n });
  const withText = (id: string, by: string) => {
    const v = ver(id);
    const host = t('hosted by {n}', { n: by });
    if (!v || !v.with.length) return host;
    return host + (i18n.lang === 'de' ? ', mit ' : ', with ') + names(v.with.map((n) => (n === me() ? (i18n.lang === 'de' ? 'dir' : 'you') : n)));
  };
</script>

{#if w}
<div class="page"><div class="backbar"><button class="btn subtle" onclick={back}><Icon name="back" />{t('Worlds')}</button></div>
  <Title text={t('Two versions of {w}', { w: w.name })} />
  <p class="muted" style="margin:.4em 0 .2em">{t('{names} each played their own copy of the version from {d}. Choose which one the crew continues.', { names: names(heads.map((h) => h.by)), d: base ? fmtWhen(base.at) : '' })}</p>
  <p class="t-cap">{t('Anyone in the crew can choose; the first choice counts and everyone sees it. The other version stays as a copy, and the crew can still switch to it later.')}</p>
  {#if base}<div class="tree" style="margin-top:.8em"><Icon name="fork" /><span>{t('Both started from: {d} · {p}', { d: fmtWhen(base.at), p: fmtPlay(base.play_ticks) })}</span></div>{/if}
  <div class="forkgrid">
    {#each heads as h, i (h.id)}
      {@const v = ver(h.id)}
      <div class="forkcard"><div class="who"><span class="avatar" style="background:{colors[i % colors.length]}">{h.by[0]}</span><div><b>{t('{n}’s version', { n: h.by })}</b><div class="t-cap">{withText(h.id, h.by)}</div></div></div>
        <dl class="facts"><dt>{t('Saved')}</dt><dd>{fmtWhen(h.at)}</dd><dt>{t('Play time')}</dt><dd>{fmtPlay(h.play_ticks)}{#if base}{' '}(+{fmtPlay(h.play_ticks - base.play_ticks)}){/if}</dd><dt>{t('Game version')}</dt><dd>{w.game_version ?? ''}</dd><dt>{t('Mods')}</dt><dd>{w.mods.map((m) => m.name).join(', ') || '–'}</dd></dl>
        <p class="t-cap">{t('{n}’s version is kept as “{c}”.', { n: heads.find((x) => x.id !== h.id)?.by ?? '', c: copyName(heads.find((x) => x.id !== h.id)?.by ?? '') })}</p>
        <button class="btn primary" onclick={() => chooseHead(w.world, h.id)}>{t('Continue with {n}’s version', { n: h.by })}</button></div>
    {/each}
  </div>
</div>
{/if}

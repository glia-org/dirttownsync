// Text tables: the English text is the key (as in the look study); de.json maps it to German.
// Placeholders {name}; in German `{n}s` is a genitive and takes an apostrophe after s, ß, x, z.
import de from '../i18n/de.json';
import type { Language } from './types';

export const i18n = $state({ lang: 'en' as Language });
const missing = new Set<string>();
/** Ticks every 30 s so relative times ("4 min ago") stay current. */
export const clock = $state({ t: 0 });

const table = de as Record<string, string>;

export function genitive(name: string): string {
  return /[sßxzSXZ]$/.test(name) ? name + '’' : name + 's';
}

export function t(key: string, p?: Record<string, string | number | null | undefined>): string {
  let r = key;
  if (i18n.lang === 'de') {
    if (table[key] != null) r = table[key];
    else if (!missing.has(key)) { console.warn('No German text for: ' + key); missing.add(key); }
  }
  if (p) {
    r = r.replace(/\{(\w+)\}(s?)/g, (m, k: string, s: string) => {
      const v = p[k];
      if (v == null) return m;
      const str = String(v);
      return i18n.lang === 'de' && s === 's' ? genitive(str) : str + s;
    });
  }
  if (i18n.lang === 'de') r = r.replace(/\.\.(?=$|[\s<])/g, '.');
  return r;
}

/** "Anna", "Ben" -> "Anna and Ben" / "Anna und Ben"; three or more: "A, B and C". */
export function joinNames(names: string[]): string {
  const and = i18n.lang === 'de' ? ' und ' : ' and ';
  if (names.length <= 1) return names.join('');
  return names.slice(0, -1).join(', ') + and + names[names.length - 1];
}

export function systemLanguage(): Language {
  return (typeof navigator !== 'undefined' && navigator.language?.toLowerCase().startsWith('de')) ? 'de' : 'en';
}

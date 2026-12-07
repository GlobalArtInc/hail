import type { Locale } from './catalogs';
import { SUPPORTED_LOCALES } from './catalogs';

const SIMPLIFIED_CHINESE_REGIONS: readonly string[] = ['cn', 'sg'];

function chineseLocale(rest: readonly string[]): Locale | null {
  if (rest.includes('hant')) {
    return null;
  }
  const [first] = rest;
  if (first === undefined || rest.includes('hans') || SIMPLIFIED_CHINESE_REGIONS.includes(first)) {
    return 'zh-CN';
  }
  return null;
}

export function languageToLocale(language: string): Locale | null {
  const [primary, ...rest] = language.trim().toLowerCase().split(/[-_]/);
  switch (primary) {
    case 'sr':
      return 'sr-Latn';
    case 'pt':
      return 'pt-BR';
    case 'zh':
      return chineseLocale(rest);
    case undefined:
      return null;
    default:
      return SUPPORTED_LOCALES.find((locale) => locale.toLowerCase() === primary) ?? null;
  }
}

export const LOCALES = [
  'en',
  'ru',
  'sr-Latn',
  'de',
  'es',
  'fr',
  'pt-BR',
  'it',
  'pl',
  'ja',
  'zh-CN',
  'tr',
] as const;

export type Locale = (typeof LOCALES)[number];

export const LOCALE_NAMES: Record<Locale, string> = {
  en: 'English',
  ru: 'Русский',
  'sr-Latn': 'Srpski',
  de: 'Deutsch',
  es: 'Español',
  fr: 'Français',
  'pt-BR': 'Português (Brasil)',
  it: 'Italiano',
  pl: 'Polski',
  ja: '日本語',
  'zh-CN': '简体中文',
  tr: 'Türkçe',
};

export const DEFAULT_LOCALE: Locale = 'en';

export const LOCALE_STORAGE_KEY = 'hail-console-locale';

const SIMPLIFIED_CHINESE_REGIONS: readonly string[] = ['cn', 'sg'];

let current: Locale = DEFAULT_LOCALE;

export function isLocale(value: unknown): value is Locale {
  return typeof value === 'string' && (LOCALES as readonly string[]).includes(value);
}

export function getLocale(): Locale {
  return current;
}

export function setLocale(locale: Locale): void {
  current = locale;
}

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
      return LOCALES.find((locale) => locale.toLowerCase() === primary) ?? null;
  }
}

export function detectLocale(stored: string | null, languages: readonly string[]): Locale {
  if (isLocale(stored)) {
    return stored;
  }
  for (const language of languages) {
    const locale = languageToLocale(language);
    if (locale !== null) {
      return locale;
    }
  }
  return DEFAULT_LOCALE;
}

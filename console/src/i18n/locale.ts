export type Locale = 'en' | 'ru';

export const LOCALES: readonly Locale[] = ['en', 'ru'];

export const DEFAULT_LOCALE: Locale = 'en';

export const LOCALE_STORAGE_KEY = 'hail-console-locale';

let current: Locale = DEFAULT_LOCALE;

export function isLocale(value: unknown): value is Locale {
  return value === 'en' || value === 'ru';
}

export function getLocale(): Locale {
  return current;
}

export function setLocale(locale: Locale): void {
  current = locale;
}

export function languageToLocale(language: string): Locale | null {
  const primary = language.trim().toLowerCase().split('-')[0];
  return isLocale(primary) ? primary : null;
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

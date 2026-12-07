import { describe, expect, it } from 'vitest';
import { LOCALES, LOCALE_NAMES, detectLocale, isLocale, languageToLocale } from './locale';

describe('locale choice', () => {
  it('prefers the stored choice, then the first supported browser language', () => {
    expect(detectLocale('ru', ['en-US'])).toBe('ru');
    expect(detectLocale('zh-CN', ['de'])).toBe('zh-CN');
    expect(detectLocale(null, ['nl-NL', 'ru-RU', 'en'])).toBe('ru');
    expect(detectLocale('xx', ['en-GB'])).toBe('en');
  });

  it('falls back to English for anything unsupported', () => {
    expect(detectLocale(null, [])).toBe('en');
    expect(detectLocale(null, ['nl-NL', 'ar'])).toBe('en');
    expect(languageToLocale('')).toBeNull();
    expect(languageToLocale('*')).toBeNull();
  });

  it('knows each language by its own name', () => {
    expect(LOCALES).toHaveLength(12);
    expect(LOCALES.map((locale) => LOCALE_NAMES[locale])).toEqual([
      'English',
      'Русский',
      'Srpski',
      'Deutsch',
      'Español',
      'Français',
      'Português (Brasil)',
      'Italiano',
      'Polski',
      '日本語',
      '简体中文',
      'Türkçe',
    ]);
    expect(isLocale('pt-BR')).toBe(true);
    expect(isLocale('pt-br')).toBe(false);
  });
});

describe('browser language matching', () => {
  const cases: [string, string | null][] = [
    ['en', 'en'],
    ['en-US', 'en'],
    ['RU-ru', 'ru'],
    ['de-AT', 'de'],
    ['es-MX', 'es'],
    ['fr-CA', 'fr'],
    ['it', 'it'],
    ['pl-PL', 'pl'],
    ['ja-JP', 'ja'],
    ['tr', 'tr'],
    ['sr', 'sr-Latn'],
    ['sr-RS', 'sr-Latn'],
    ['sr-Cyrl-RS', 'sr-Latn'],
    ['sr-Latn-ME', 'sr-Latn'],
    ['SR_latn', 'sr-Latn'],
    ['pt', 'pt-BR'],
    ['pt-PT', 'pt-BR'],
    ['pt-br', 'pt-BR'],
    ['zh', 'zh-CN'],
    ['zh-CN', 'zh-CN'],
    ['zh-cn', 'zh-CN'],
    ['zh-SG', 'zh-CN'],
    ['zh-Hans', 'zh-CN'],
    ['zh-Hans-HK', 'zh-CN'],
    ['zh-TW', null],
    ['zh-HK', null],
    ['zh-Hant', null],
    ['zh-Hant-CN', null],
    ['nl', null],
    ['english', null],
  ];

  it.each(cases)('maps %s to %s', (language, expected) => {
    expect(languageToLocale(language)).toBe(expected);
  });

  it('skips an unmatched language and takes the next one', () => {
    expect(detectLocale(null, ['zh-TW', 'zh-HK', 'pt-PT'])).toBe('pt-BR');
  });
});

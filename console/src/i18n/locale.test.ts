import { describe, expect, it } from 'vitest';
import { detectLocale, languageToLocale } from './locale';

describe('locale choice', () => {
  it('prefers the stored choice, then the first supported browser language', () => {
    expect(detectLocale('ru', ['en-US'])).toBe('ru');
    expect(detectLocale(null, ['de-DE', 'ru-RU', 'en'])).toBe('ru');
    expect(detectLocale('fr', ['en-GB'])).toBe('en');
  });

  it('falls back to English for anything unsupported', () => {
    expect(detectLocale(null, [])).toBe('en');
    expect(detectLocale(null, ['ja-JP'])).toBe('en');
    expect(languageToLocale('RU-ru')).toBe('ru');
    expect(languageToLocale('')).toBeNull();
  });
});

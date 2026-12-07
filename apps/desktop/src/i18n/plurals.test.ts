import { describe, expect, it } from 'vitest';
import { createTranslate, formatMessage } from './index';
import type { Locale } from './index';

interface PluralCase {
  locale: Locale;
  count: number;
  form: string;
}

const PROBE = '{count, plural, one {one} few {few} many {many} other {other}}';

const CASES: readonly PluralCase[] = [
  { locale: 'pl', count: 1, form: 'one' },
  { locale: 'pl', count: 2, form: 'few' },
  { locale: 'pl', count: 5, form: 'many' },
  { locale: 'pl', count: 12, form: 'many' },
  { locale: 'pl', count: 22, form: 'few' },
  { locale: 'pl', count: 1.5, form: 'other' },
  { locale: 'sr-Latn', count: 1, form: 'one' },
  { locale: 'sr-Latn', count: 2, form: 'few' },
  { locale: 'sr-Latn', count: 5, form: 'other' },
  { locale: 'sr-Latn', count: 12, form: 'other' },
  { locale: 'sr-Latn', count: 21, form: 'one' },
  { locale: 'sr-Latn', count: 22, form: 'few' },
  { locale: 'sr-Latn', count: 1.5, form: 'other' },
  { locale: 'ru', count: 21, form: 'one' },
  { locale: 'ru', count: 12, form: 'many' },
  { locale: 'es', count: 2, form: 'other' },
  { locale: 'es', count: 1000000, form: 'many' },
  { locale: 'fr', count: 1.5, form: 'one' },
  { locale: 'fr', count: 1000000, form: 'many' },
];

describe('plural forms', () => {
  it.each(CASES)('picks $form for $count in $locale', ({ locale, count, form }) => {
    expect(formatMessage(PROBE, { count }, locale)).toBe(form);
  });

  it('declines Polish catalogue texts by the count', () => {
    const t = createTranslate('pl');
    expect(t('app.compact.status', { count: 1 })).toBe('1 zarejestrowane konto');
    expect(t('app.compact.status', { count: 22 })).toBe('22 zarejestrowane konta');
    expect(t('app.compact.status', { count: 12 })).toBe('12 zarejestrowanych kont');
    expect(t('app.compact.status', { count: 1.5 })).toBe('1,5 zarejestrowanego konta');
  });

  it('declines Serbian catalogue texts by the count', () => {
    const t = createTranslate('sr-Latn');
    expect(t('app.compact.status', { count: 21 })).toBe('21 nalog registrovan');
    expect(t('app.compact.status', { count: 22 })).toBe('22 naloga registrovano');
  });
});

import { beforeAll, describe, expect, it } from 'vitest';
import { formatMessage } from './format';
import { loadCatalogue, setLocale, t } from './index';
import type { Locale } from './locale';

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
  beforeAll(async () => {
    await loadCatalogue('pl');
    await loadCatalogue('sr-Latn');
  });

  it.each(CASES)('picks $form for $count in $locale', ({ locale, count, form }) => {
    expect(formatMessage(PROBE, { count }, locale)).toBe(form);
  });

  it('declines Polish catalogue texts by the count', () => {
    setLocale('pl');
    expect(t('console.accounts.count', { count: 1 })).toBe('1 konto');
    expect(t('console.accounts.count', { count: 22 })).toBe('22 konta');
    expect(t('console.accounts.count', { count: 12 })).toBe('12 kont');
    expect(t('console.accounts.count', { count: 1.5 })).toBe('1,5 konta');
  });

  it('declines Serbian catalogue texts by the count', () => {
    setLocale('sr-Latn');
    expect(t('console.accounts.assignee.group', { count: 21 })).toBe('Grupa · 21 član');
    expect(t('console.accounts.assignee.group', { count: 22 })).toBe('Grupa · 22 člana');
    expect(t('console.accounts.assignee.group', { count: 5 })).toBe('Grupa · 5 članova');
  });
});

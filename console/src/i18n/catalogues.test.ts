import { beforeAll, describe, expect, it } from 'vitest';
import { catalogues, loadCatalogue } from './catalogues';
import type { Catalogue, MessageKey } from './catalogues';
import en from './en.json';
import { formatMessage, placeholderNames, pluralSelectors } from './format';
import { LOCALES, setLocale } from './locale';
import type { Locale } from './locale';

type Translated = Exclude<Locale, 'en'>;

const TRANSLATED: readonly Translated[] = LOCALES.filter(
  (locale): locale is Translated => locale !== 'en',
);

const NOT_YET_TRANSLATED: readonly MessageKey[] = [
  'console.policies.manual.view_only',
  'console.policies.manual.view_only.hint',
];

const FORMS: Record<Translated, readonly string[]> = {
  ru: ['one', 'few', 'many', 'other'],
  'sr-Latn': ['one', 'few', 'other'],
  de: ['one', 'other'],
  es: ['one', 'many', 'other'],
  fr: ['one', 'many', 'other'],
  'pt-BR': ['one', 'many', 'other'],
  it: ['one', 'many', 'other'],
  pl: ['one', 'few', 'many', 'other'],
  ja: ['other'],
  'zh-CN': ['other'],
  tr: ['one', 'other'],
};

const ENGLISH_KEYS = Object.keys(en) as MessageKey[];

function sorted(names: string[]): string {
  return [...names].sort().join();
}

function catalogueOf(locale: Locale): Catalogue {
  const catalogue = catalogues[locale];
  if (catalogue === undefined) {
    throw new Error(`The ${locale} catalogue is not loaded`);
  }
  return catalogue;
}

beforeAll(async () => {
  await Promise.all(TRANSLATED.map(loadCatalogue));
});

describe.each(TRANSLATED)('%s catalogue', (locale) => {
  it('has the English keys, except those listed as not yet translated, and no other key', () => {
    const keys = Object.keys(catalogueOf(locale));
    const extra = keys.filter((key) => !Object.hasOwn(en, key));
    const missing = ENGLISH_KEYS.filter(
      (key) => !keys.includes(key) && !NOT_YET_TRANSLATED.includes(key),
    );
    expect({ extra, missing }).toEqual({ extra: [], missing: [] });
  });

  it('keeps the placeholders of every English text', () => {
    const catalogue = catalogueOf(locale);
    const mismatched = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return (
        text !== undefined && sorted(placeholderNames(en[key])) !== sorted(placeholderNames(text))
      );
    });
    expect(mismatched).toEqual([]);
  });

  it('has every plural form of the language in every plural', () => {
    const wrong = Object.entries(catalogueOf(locale)).flatMap(([key, text]) =>
      pluralSelectors(text)
        .filter((selectors) => {
          const named = selectors.filter((selector) => !selector.startsWith('='));
          return FORMS[locale].some((form) => !named.includes(form));
        })
        .map(() => key),
    );
    expect(wrong).toEqual([]);
  });

  it('keeps a plural wherever the English text has one', () => {
    const catalogue = catalogueOf(locale);
    const lost = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return text !== undefined && pluralSelectors(en[key]).length !== pluralSelectors(text).length;
    });
    expect(lost).toEqual([]);
  });

  it('formats every message for every plural form of the language', () => {
    setLocale(locale);
    for (const [key, text] of Object.entries(catalogueOf(locale))) {
      for (const count of [0, 1, 2, 3, 5, 11, 21, 1.5, 1000000]) {
        const params = Object.fromEntries(placeholderNames(text).map((name) => [name, count]));
        expect(() => formatMessage(text, params, locale), key).not.toThrow();
      }
    }
  });

  it('is translated: few texts equal the English ones', () => {
    const catalogue = catalogueOf(locale);
    const same = ENGLISH_KEYS.filter((key) => catalogue[key] === en[key]);
    expect(same.length).toBeLessThan(ENGLISH_KEYS.length * 0.1);
    expect(catalogue['console.users.title']).not.toBe(en['console.users.title']);
  });
});

describe('not yet translated list', () => {
  it('names only English keys that really lack a translation somewhere', () => {
    for (const key of NOT_YET_TRANSLATED) {
      expect(Object.hasOwn(en, key), key).toBe(true);
      expect(
        TRANSLATED.some((locale) => !Object.hasOwn(catalogueOf(locale), key)),
        key,
      ).toBe(true);
    }
  });
});

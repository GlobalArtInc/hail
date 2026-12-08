import { describe, expect, it } from 'vitest';
import { CATALOGS, ENGLISH, SUPPORTED_LOCALES } from './catalogs';
import type { Locale, TranslationKey } from './catalogs';
import { createTranslate, formatMessage, lookupMessage } from './index';

type Translated = Exclude<Locale, 'en'>;

const TRANSLATED: readonly Translated[] = SUPPORTED_LOCALES.filter(
  (locale): locale is Translated => locale !== 'en',
);

const NOT_YET_TRANSLATED: readonly TranslationKey[] = [
  'app.settings.accounts.add_view_only',
  'app.settings.accounts.view_only',
  'app.callfail.body',
  'app.callfail.dismiss',
  'app.callfail.reason.busy',
  'app.callfail.reason.failed',
  'app.callfail.reason.forbidden',
  'app.callfail.reason.incomplete',
  'app.callfail.reason.media',
  'app.callfail.reason.network',
  'app.callfail.reason.no_answer',
  'app.callfail.reason.not_found',
  'app.callfail.reason.other',
  'app.callfail.reason.refused',
  'app.callfail.reason.server',
  'app.callfail.reason.unavailable',
  'app.callfail.title',
  'app.audio.sounds.hint',
  'app.audio.sounds.key_tones',
  'app.audio.sounds.region',
  'app.audio.sounds.region.europe',
  'app.audio.sounds.region.us',
  'app.audio.sounds.ringback',
  'app.audio.sounds.ringtone',
  'app.audio.sounds.title',
  'app.secret_store.reason.missing_entitlement',
  'app.secret_store.reason.no_default_collection',
  'app.secret_store.reason.no_keychain',
  'app.secret_store.reason.no_secret_service',
  'app.secret_store.reason.no_session_bus',
  'app.secret_store.reason.unknown',
  'app.secret_store.reason.unsupported_platform',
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

const ENGLISH_KEYS = Object.keys(ENGLISH) as TranslationKey[];

function closing(text: string, open: number): number {
  let depth = 0;
  for (let index = open; index < text.length; index += 1) {
    const char = text.charAt(index);
    if (char === '{') {
      depth += 1;
    } else if (char === '}') {
      depth -= 1;
      if (depth === 0) {
        return index;
      }
    }
  }
  throw new Error(`Unbalanced braces in: ${text}`);
}

interface Branch {
  selector: string;
  text: string;
}

function options(body: string): Branch[] {
  const found: Branch[] = [];
  let cursor = 0;
  for (;;) {
    const open = body.indexOf('{', cursor);
    if (open === -1) {
      return found;
    }
    const close = closing(body, open);
    found.push({ selector: body.slice(cursor, open).trim(), text: body.slice(open + 1, close) });
    cursor = close + 1;
  }
}

interface Shape {
  names: string[];
  plurals: string[][];
}

function shape(template: string): Shape {
  const result: Shape = { names: [], plurals: [] };
  let cursor = 0;
  for (;;) {
    const open = template.indexOf('{', cursor);
    if (open === -1) {
      return { names: [...new Set(result.names)].sort(), plurals: result.plurals };
    }
    const close = closing(template, open);
    const inner = template.slice(open + 1, close);
    const comma = inner.indexOf(',');
    if (comma === -1) {
      result.names.push(inner.trim());
    } else {
      result.names.push(inner.slice(0, comma).trim());
      const rest = inner.slice(comma + 1);
      const branches = options(rest.slice(rest.indexOf(',') + 1));
      result.plurals.push(branches.map((branch) => branch.selector));
      for (const branch of branches) {
        const nested = shape(branch.text);
        result.names.push(...nested.names);
        result.plurals.push(...nested.plurals);
      }
    }
    cursor = close + 1;
  }
}

describe.each(TRANSLATED)('%s catalogue', (locale) => {
  const catalogue = CATALOGS[locale];

  it('has the English keys, except those listed as not yet translated, and no other key', () => {
    const keys = Object.keys(catalogue);
    const extra = keys.filter((key) => !Object.hasOwn(ENGLISH, key));
    const missing = ENGLISH_KEYS.filter(
      (key) => !keys.includes(key) && !NOT_YET_TRANSLATED.includes(key),
    );
    expect({ extra, missing }).toEqual({ extra: [], missing: [] });
  });

  it('keeps the placeholders of every English text', () => {
    const mismatched = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return text !== undefined && shape(ENGLISH[key]).names.join() !== shape(text).names.join();
    });
    expect(mismatched).toEqual([]);
  });

  it('has every plural form of the language in every plural', () => {
    const wrong = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return (
        text !== undefined &&
        shape(text).plurals.some((selectors) =>
          FORMS[locale].some((form) => !selectors.includes(form)),
        )
      );
    });
    expect(wrong).toEqual([]);
  });

  it('keeps a plural wherever the English text has one', () => {
    const lost = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return (
        text !== undefined && shape(ENGLISH[key]).plurals.length !== shape(text).plurals.length
      );
    });
    expect(lost).toEqual([]);
  });

  it('formats every message for every plural form of the language', () => {
    for (const key of ENGLISH_KEYS) {
      const text = catalogue[key];
      if (text === undefined) {
        continue;
      }
      for (const count of [0, 1, 2, 3, 5, 11, 21, 1.5, 1000000]) {
        const params = Object.fromEntries(shape(text).names.map((name) => [name, count]));
        expect(() => formatMessage(text, params, locale), key).not.toThrow();
      }
    }
  });

  it('is translated: few texts equal the English ones', () => {
    const same = ENGLISH_KEYS.filter((key) => catalogue[key] === ENGLISH[key]);
    expect(same.length).toBeLessThan(ENGLISH_KEYS.length * 0.1);
  });
});

describe('not yet translated list', () => {
  it('names only English keys that really lack a translation somewhere', () => {
    for (const key of NOT_YET_TRANSLATED) {
      expect(Object.hasOwn(ENGLISH, key), key).toBe(true);
      expect(
        TRANSLATED.some((locale) => !Object.hasOwn(CATALOGS[locale], key)),
        key,
      ).toBe(true);
    }
  });
});

describe('translation lookup', () => {
  it('uses the chosen language, then English, then the key itself', () => {
    const catalogue = { 'common.duration': '{minutes}.{seconds}' };
    const params = { minutes: '04', seconds: '12' };
    expect(lookupMessage(catalogue, 'common.duration', params, 'de')).toBe('04.12');
    expect(lookupMessage({}, 'common.duration', params, 'de')).toBe('04:12');
    expect(lookupMessage({}, 'not.a.key' as TranslationKey, params, 'de')).toBe('not.a.key');
  });

  it('formats an English fallback with English plural rules', () => {
    expect(lookupMessage({}, 'app.compact.status', { count: 21 }, 'ru')).toBe(
      '21 accounts registered',
    );
    expect(createTranslate('ru')('app.compact.status', { count: 21 })).toBe(
      '21 аккаунт зарегистрирован',
    );
  });
});

import { describe, expect, it } from 'vitest';
import en from './en.json';
import {
  createTranslate,
  formatDuration,
  formatMessage,
  languageToLocale,
  resolveLocale,
} from './index';

describe('formatMessage', () => {
  it('substitutes named parameters', () => {
    expect(formatMessage('Call {name} on {line}', { name: 'Ana', line: 7 }, 'en')).toBe(
      'Call Ana on 7',
    );
  });

  it('keeps the placeholder visible when a parameter is missing', () => {
    expect(formatMessage('Hello {name}', {}, 'en')).toBe('Hello {name}');
  });

  it('selects plural branches', () => {
    const template = '{count, plural, one {# account} other {# accounts}}';
    expect(formatMessage(template, { count: 1 }, 'en')).toBe('1 account');
    expect(formatMessage(template, { count: 3 }, 'en')).toBe('3 accounts');
    expect(formatMessage(template, { count: 0 }, 'en')).toBe('0 accounts');
  });

  it('supports exact plural matches and nested placeholders', () => {
    const template = '{count, plural, =0 {None for {who}} other {# for {who}}}';
    expect(formatMessage(template, { count: 0, who: 'Ana' }, 'en')).toBe('None for Ana');
    expect(formatMessage(template, { count: 12, who: 'Ana' }, 'en')).toBe('12 for Ana');
  });

  it('translates catalog keys with parameters', () => {
    const t = createTranslate('en');
    expect(t('app.compact.status', { count: 3 })).toBe('3 accounts registered');
    expect(t('app.call.on_hold', { time: '01:03' })).toBe('On hold · 01:03');
  });
});

describe('locale resolution', () => {
  it('falls back to English for unsupported system languages', () => {
    expect(resolveLocale('system', ['nl-NL', 'ar'])).toBe('en');
    expect(resolveLocale('system', [])).toBe('en');
  });

  it('honours an explicit preference over the system language', () => {
    expect(resolveLocale('en', ['de'])).toBe('en');
    expect(resolveLocale('zh-CN', ['de'])).toBe('zh-CN');
  });

  it('takes the first system language that is supported', () => {
    expect(resolveLocale('system', ['en-GB'])).toBe('en');
    expect(resolveLocale('system', ['nl-NL', 'ru-RU', 'en'])).toBe('ru');
    expect(resolveLocale('system', ['zh-TW', 'pt-PT'])).toBe('pt-BR');
  });
});

describe('system language matching', () => {
  const cases: [string, string | null][] = [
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
    ['SR_latn', 'sr-Latn'],
    ['pt', 'pt-BR'],
    ['pt-PT', 'pt-BR'],
    ['pt-br', 'pt-BR'],
    ['zh', 'zh-CN'],
    ['zh-cn', 'zh-CN'],
    ['zh-SG', 'zh-CN'],
    ['zh-Hans', 'zh-CN'],
    ['zh-Hans-HK', 'zh-CN'],
    ['zh-TW', null],
    ['zh-HK', null],
    ['zh-Hant', null],
    ['zh-Hant-CN', null],
    ['nl', null],
    ['', null],
    ['*', null],
  ];

  it.each(cases)('maps %s to %s', (language, expected) => {
    expect(languageToLocale(language)).toBe(expected);
  });
});

describe('catalog', () => {
  it('only carries the namespaces the desktop app uses', () => {
    const prefixes = new Set(Object.keys(en).map((key) => key.split('.')[0]));
    expect([...prefixes].sort()).toEqual(['app', 'common', 'error']);
  });

  it('formats durations', () => {
    expect(formatDuration(252, 'en')).toBe('04:12');
    expect(formatDuration(-3, 'en')).toBe('00:00');
    expect(formatDuration(6005, 'en')).toBe('100:05');
    expect(formatDuration(252, 'ja')).toBe('04:12');
  });
});

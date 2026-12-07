import { CATALOGS, ENGLISH } from './catalogs';
import type { Locale, Messages, TranslationKey } from './catalogs';
import { languageToLocale } from './match';

export type { Locale, Messages, TranslationKey } from './catalogs';
export { LOCALE_NAMES, SUPPORTED_LOCALES } from './catalogs';
export { languageToLocale } from './match';
export type LocalePreference = 'system' | Locale;
export type TranslateParams = Readonly<Record<string, string | number>>;
export type Translate = (key: TranslationKey, params?: TranslateParams) => string;

export const DEFAULT_LOCALE: Locale = 'en';

export function resolveLocale(
  preference: LocalePreference,
  systemLanguages: readonly string[],
): Locale {
  if (preference !== 'system') {
    return preference;
  }
  for (const language of systemLanguages) {
    const match = languageToLocale(language);
    if (match !== null) {
      return match;
    }
  }
  return DEFAULT_LOCALE;
}

function findClosingBrace(template: string, open: number): number {
  let depth = 0;
  for (let index = open; index < template.length; index += 1) {
    const char = template[index];
    if (char === '{') {
      depth += 1;
    } else if (char === '}') {
      depth -= 1;
      if (depth === 0) {
        return index;
      }
    }
  }
  return template.length;
}

function skipSpaces(text: string, from: number): number {
  let index = from;
  while (index < text.length && /\s/.test(text.charAt(index))) {
    index += 1;
  }
  return index;
}

function choosePlural(
  options: string,
  count: number,
  locale: Locale,
  params: TranslateParams,
): string {
  const branches = new Map<string, string>();
  let cursor = skipSpaces(options, 0);
  while (cursor < options.length) {
    const open = options.indexOf('{', cursor);
    if (open === -1) {
      break;
    }
    const selector = options.slice(cursor, open).trim();
    const close = findClosingBrace(options, open);
    branches.set(selector, options.slice(open + 1, close));
    cursor = skipSpaces(options, close + 1);
  }
  const category = new Intl.PluralRules(locale).select(count);
  const chosen =
    branches.get(`=${String(count)}`) ?? branches.get(category) ?? branches.get('other');
  if (chosen === undefined) {
    return '';
  }
  const formattedCount = new Intl.NumberFormat(locale).format(count);
  return formatMessage(chosen.replaceAll('#', formattedCount), params, locale);
}

function formatArgument(body: string, params: TranslateParams, locale: Locale): string {
  const firstComma = body.indexOf(',');
  const name = (firstComma === -1 ? body : body.slice(0, firstComma)).trim();
  const value = params[name];
  if (value === undefined) {
    return `{${name}}`;
  }
  if (firstComma === -1) {
    return String(value);
  }
  const rest = body.slice(firstComma + 1);
  const secondComma = rest.indexOf(',');
  const kind = (secondComma === -1 ? rest : rest.slice(0, secondComma)).trim();
  if (kind === 'plural' && secondComma !== -1 && typeof value === 'number') {
    return choosePlural(rest.slice(secondComma + 1), value, locale, params);
  }
  return `{${name}}`;
}

export function formatMessage(template: string, params: TranslateParams, locale: Locale): string {
  let output = '';
  let index = 0;
  while (index < template.length) {
    const char = template.charAt(index);
    if (char === '{') {
      const close = findClosingBrace(template, index);
      output += formatArgument(template.slice(index + 1, close), params, locale);
      index = close + 1;
    } else {
      output += char;
      index += 1;
    }
  }
  return output;
}

export function lookupMessage(
  catalogue: Messages,
  key: TranslationKey,
  params: TranslateParams,
  locale: Locale,
): string {
  const text = catalogue[key];
  if (text !== undefined) {
    return formatMessage(text, params, locale);
  }
  return Object.hasOwn(ENGLISH, key) ? formatMessage(ENGLISH[key], params, 'en') : key;
}

export function translateMessage(
  key: TranslationKey,
  params: TranslateParams,
  locale: Locale,
): string {
  return lookupMessage(CATALOGS[locale], key, params, locale);
}

export function createTranslate(locale: Locale): Translate {
  return (key, params = {}) => translateMessage(key, params, locale);
}

export function formatDuration(totalSeconds: number, locale: Locale): string {
  const seconds = Math.max(0, Math.floor(totalSeconds));
  const digits = new Intl.NumberFormat(locale, { minimumIntegerDigits: 2, useGrouping: false });
  return translateMessage(
    'common.duration',
    { minutes: digits.format(Math.floor(seconds / 60)), seconds: digits.format(seconds % 60) },
    locale,
  );
}

export function formatClock(epochMs: number, locale: Locale): string {
  return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }).format(epochMs);
}

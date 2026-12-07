import { getLocale } from './locale';
import type { Locale } from './locale';

export type MessageParams = Record<string, string | number>;

interface PluralOption {
  selector: string;
  text: string;
}

const pluralRulesByLocale = new Map<string, Intl.PluralRules>();
const numberFormatByLocale = new Map<string, Intl.NumberFormat>();

function pluralRules(locale: Locale): Intl.PluralRules {
  let rules = pluralRulesByLocale.get(locale);
  if (rules === undefined) {
    rules = new Intl.PluralRules(locale);
    pluralRulesByLocale.set(locale, rules);
  }
  return rules;
}

function numberFormat(locale: Locale): Intl.NumberFormat {
  let format = numberFormatByLocale.get(locale);
  if (format === undefined) {
    format = new Intl.NumberFormat(locale);
    numberFormatByLocale.set(locale, format);
  }
  return format;
}

function matchingBrace(text: string, open: number): number {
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
  throw new Error(`Unbalanced braces in message: ${text}`);
}

function parsePluralOptions(source: string): PluralOption[] {
  const options: PluralOption[] = [];
  let cursor = 0;
  while (cursor < source.length) {
    const open = source.indexOf('{', cursor);
    if (open === -1) {
      break;
    }
    const selector = source.slice(cursor, open).trim();
    const close = matchingBrace(source, open);
    options.push({ selector, text: source.slice(open + 1, close) });
    cursor = close + 1;
  }
  return options;
}

const NOT_A_NUMBER = '—';

function placeholder(name: string): string {
  return `{${name}}`;
}

function lookup(params: MessageParams, name: string): string {
  const value = params[name];
  return value === undefined ? placeholder(name) : String(value);
}

function renderPlural(
  name: string,
  optionsSource: string,
  params: MessageParams,
  message: string,
  locale: Locale,
): string {
  const raw = params[name];
  const count = raw === undefined ? Number.NaN : Number(raw);
  const known = Number.isFinite(count);
  const options = parsePluralOptions(optionsSource);
  const exact = known
    ? options.find((option) => option.selector === `=${String(count)}`)
    : undefined;
  const chosen =
    exact ??
    (known
      ? options.find((option) => option.selector === pluralRules(locale).select(count))
      : undefined) ??
    options.find((option) => option.selector === 'other');
  if (!chosen) {
    throw new Error(`Plural "${name}" has no matching option in: ${message}`);
  }
  const shown = known
    ? numberFormat(locale).format(count)
    : raw === undefined
      ? placeholder(name)
      : NOT_A_NUMBER;
  return render(chosen.text.replaceAll('#', shown), params, message, locale);
}

function render(template: string, params: MessageParams, message: string, locale: Locale): string {
  let output = '';
  let cursor = 0;
  while (cursor < template.length) {
    const open = template.indexOf('{', cursor);
    if (open === -1) {
      output += template.slice(cursor);
      break;
    }
    output += template.slice(cursor, open);
    const close = matchingBrace(template, open);
    const inner = template.slice(open + 1, close);
    const firstComma = inner.indexOf(',');
    if (firstComma === -1) {
      output += lookup(params, inner.trim());
    } else {
      const name = inner.slice(0, firstComma).trim();
      const rest = inner.slice(firstComma + 1);
      const secondComma = rest.indexOf(',');
      const kind = rest.slice(0, secondComma).trim();
      if (kind !== 'plural') {
        throw new Error(`Unsupported argument type "${kind}" in: ${message}`);
      }
      output += renderPlural(name, rest.slice(secondComma + 1), params, message, locale);
    }
    cursor = close + 1;
  }
  return output;
}

export function formatMessage(
  message: string,
  params: MessageParams = {},
  locale: Locale = getLocale(),
): string {
  return render(message, params, message, locale);
}

export function placeholderNames(message: string): string[] {
  const names = new Set<string>();
  const scan = (template: string): void => {
    let cursor = 0;
    while (cursor < template.length) {
      const open = template.indexOf('{', cursor);
      if (open === -1) {
        return;
      }
      const close = matchingBrace(template, open);
      const inner = template.slice(open + 1, close);
      const firstComma = inner.indexOf(',');
      if (firstComma === -1) {
        names.add(inner.trim());
      } else {
        names.add(inner.slice(0, firstComma).trim());
        const rest = inner.slice(firstComma + 1);
        const body = rest.slice(rest.indexOf(',') + 1);
        for (const option of parsePluralOptions(body)) {
          scan(option.text);
        }
      }
      cursor = close + 1;
    }
  };
  scan(message);
  return [...names];
}

export function pluralSelectors(message: string): string[][] {
  const blocks: string[][] = [];
  const scan = (template: string): void => {
    let cursor = 0;
    while (cursor < template.length) {
      const open = template.indexOf('{', cursor);
      if (open === -1) {
        return;
      }
      const close = matchingBrace(template, open);
      const inner = template.slice(open + 1, close);
      const firstComma = inner.indexOf(',');
      if (firstComma !== -1) {
        const rest = inner.slice(firstComma + 1);
        const options = parsePluralOptions(rest.slice(rest.indexOf(',') + 1));
        blocks.push(options.map((option) => option.selector));
        for (const option of options) {
          scan(option.text);
        }
      }
      cursor = close + 1;
    }
  };
  scan(message);
  return blocks;
}

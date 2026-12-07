import { getLocale } from './i18n/locale';
import type { Locale } from './i18n/locale';

const DATE_LOCALES: Record<Locale, string> = {
  en: 'en-GB',
  ru: 'ru-RU',
  'sr-Latn': 'sr-Latn-RS',
  de: 'de-DE',
  es: 'es-ES',
  fr: 'fr-FR',
  'pt-BR': 'pt-BR',
  it: 'it-IT',
  pl: 'pl-PL',
  ja: 'ja-JP',
  'zh-CN': 'zh-CN',
  tr: 'tr-TR',
};

interface Formats {
  dateTime: Intl.DateTimeFormat;
  dateTimeSeconds: Intl.DateTimeFormat;
  dayMonth: Intl.DateTimeFormat;
  timeOnly: Intl.DateTimeFormat;
  list: Intl.ListFormat;
}

const cache = new Map<Locale, Formats>();

function formats(): Formats {
  const locale = getLocale();
  const cached = cache.get(locale);
  if (cached !== undefined) {
    return cached;
  }
  const tag = DATE_LOCALES[locale];
  const created: Formats = {
    dateTime: new Intl.DateTimeFormat(tag, {
      day: 'numeric',
      month: 'short',
      year: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }),
    dateTimeSeconds: new Intl.DateTimeFormat(tag, {
      day: 'numeric',
      month: 'short',
      year: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hour12: false,
    }),
    dayMonth: new Intl.DateTimeFormat(tag, { day: 'numeric', month: 'short' }),
    timeOnly: new Intl.DateTimeFormat(tag, {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }),
    list: new Intl.ListFormat(locale, { style: 'long', type: 'conjunction' }),
  };
  cache.set(locale, created);
  return created;
}

export const NO_VALUE = '—';

function parseTime(iso: string): Date | null {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

function formatWith(format: Intl.DateTimeFormat, iso: string): string {
  const date = parseTime(iso);
  return date === null ? NO_VALUE : format.format(date);
}

export function formatDateTime(iso: string): string {
  return formatWith(formats().dateTime, iso);
}

export function formatDateTimeSeconds(iso: string): string {
  return formatWith(formats().dateTimeSeconds, iso);
}

export function formatDayMonth(iso: string): string {
  return formatWith(formats().dayMonth, iso);
}

export function formatTime(iso: string): string {
  return formatWith(formats().timeOnly, iso);
}

export function formatList(items: readonly string[]): string {
  return formats().list.format(items.map(String));
}

export function timeZoneLabel(date: Date = new Date()): string {
  if (Number.isNaN(date.getTime())) {
    return NO_VALUE;
  }
  const offset = -date.getTimezoneOffset();
  const sign = offset < 0 ? '-' : '+';
  const absolute = Math.abs(offset);
  const hours = String(Math.floor(absolute / 60)).padStart(2, '0');
  const minutes = String(absolute % 60).padStart(2, '0');
  return `UTC${sign}${hours}:${minutes}`;
}

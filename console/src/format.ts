const LOCALE = 'en-GB';

const dateTime = new Intl.DateTimeFormat(LOCALE, {
  day: 'numeric',
  month: 'short',
  year: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
  hour12: false,
});

const dateTimeSeconds = new Intl.DateTimeFormat(LOCALE, {
  day: 'numeric',
  month: 'short',
  year: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  hour12: false,
});

const dayMonth = new Intl.DateTimeFormat(LOCALE, { day: 'numeric', month: 'short' });

const timeOnly = new Intl.DateTimeFormat(LOCALE, {
  hour: '2-digit',
  minute: '2-digit',
  hour12: false,
});

const list = new Intl.ListFormat('en', { style: 'long', type: 'conjunction' });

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
  return formatWith(dateTime, iso);
}

export function formatDateTimeSeconds(iso: string): string {
  return formatWith(dateTimeSeconds, iso);
}

export function formatDayMonth(iso: string): string {
  return formatWith(dayMonth, iso);
}

export function formatTime(iso: string): string {
  return formatWith(timeOnly, iso);
}

export function formatList(items: readonly string[]): string {
  return list.format(items.map(String));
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

import { describe, expect, it } from 'vitest';
import {
  NO_VALUE,
  formatDateTime,
  formatDateTimeSeconds,
  formatDayMonth,
  formatTime,
  timeZoneLabel,
} from './format';

describe('formatters', () => {
  it('format a valid timestamp', () => {
    expect(formatDateTime('2026-11-30T09:05:00Z')).toBe('30 Nov 2026, 09:05');
    expect(timeZoneLabel(new Date('2026-11-30T09:05:00Z'))).toBe('UTC+00:00');
  });

  it('show a dash instead of throwing on a timestamp that is not one', () => {
    for (const format of [formatDateTime, formatDateTimeSeconds, formatDayMonth, formatTime]) {
      expect(format('not a time')).toBe(NO_VALUE);
      expect(format('')).toBe(NO_VALUE);
    }
    expect(timeZoneLabel(new Date('not a time'))).toBe(NO_VALUE);
  });
});

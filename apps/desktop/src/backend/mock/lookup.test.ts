import { describe, expect, it } from 'vitest';
import { CONTACTS, HISTORY } from './fixtures';
import { mockDirectoryPage, mockHistoryPage } from './lookup';

describe('mock history pages', () => {
  it('walks every entry once in order across pages', () => {
    const seen: string[] = [];
    let cursor: string | null = null;
    do {
      const next = mockHistoryPage(HISTORY, { cursor, search: null }, 3);
      seen.push(...next.entries.map((entry) => entry.id));
      cursor = next.nextCursor;
    } while (cursor !== null);
    expect(seen).toEqual(HISTORY.map((entry) => entry.id));
  });

  it('searches by name or number and refuses a cursor that is not an offset', () => {
    const hits = mockHistoryPage(HISTORY, { cursor: null, search: '555 0177' });
    expect(hits.entries.map((entry) => entry.id)).toEqual(['h6']);
    expect(() => mockHistoryPage(HISTORY, { cursor: 'x', search: null })).toThrow();
  });
});

describe('mock directory pages', () => {
  it('leaves personal contacts out and pages without repeating', () => {
    const first = mockDirectoryPage(CONTACTS, 'a', null, 2);
    const second = mockDirectoryPage(CONTACTS, 'a', first.nextCursor, 2);
    const ids = [...first.contacts, ...second.contacts].map((entry) => entry.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids).not.toContain('c-omar');
  });
});

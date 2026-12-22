import { mockAvatarTokenOf } from './avatar';
import { matchesQuery } from '../party';
import type {
  Contact,
  DirectoryEntry,
  DirectoryPageResult,
  HistoryEntry,
  HistoryPageQuery,
  HistoryPageResult,
} from '../types';

export const MOCK_HISTORY_PAGE = 50;
export const MOCK_DIRECTORY_PAGE = 20;
const MOCK_SOURCE = 'hail.example.com';

function offsetOf(cursor: string | null): number {
  if (cursor === null) {
    return 0;
  }
  if (!/^\d+$/u.test(cursor)) {
    throw new Error('invalid_argument');
  }
  return Number(cursor);
}

function nextOffset(offset: number, size: number, total: number): string | null {
  return offset + size < total ? String(offset + size) : null;
}

function matchesHistory(entry: HistoryEntry, search: string): boolean {
  const needle = search.toLocaleLowerCase();
  return [entry.party.number, entry.party.name ?? '']
    .map((value) => value.toLocaleLowerCase())
    .some((value) => value.includes(needle));
}

export function mockHistoryPage(
  history: readonly HistoryEntry[],
  query: HistoryPageQuery,
  size = MOCK_HISTORY_PAGE,
): HistoryPageResult {
  const matching =
    query.search === null
      ? history
      : history.filter((entry) => matchesHistory(entry, query.search ?? ''));
  const offset = offsetOf(query.cursor);
  return {
    entries: matching.slice(offset, offset + size),
    nextCursor: nextOffset(offset, size, matching.length),
  };
}

function directoryEntry(contact: Contact): DirectoryEntry {
  return {
    ...contact,
    extensions: contact.extension === null ? [] : [contact.extension],
    source: MOCK_SOURCE,
    avatar: mockAvatarTokenOf(contact.id),
  };
}

export function mockDirectoryPage(
  contacts: readonly Contact[],
  text: string,
  cursor: string | null,
  size = MOCK_DIRECTORY_PAGE,
): DirectoryPageResult {
  const matching = contacts.filter((contact) => !contact.personal && matchesQuery(contact, text));
  const offset = offsetOf(cursor);
  return {
    status: 'ok',
    contacts: matching.slice(offset, offset + size).map(directoryEntry),
    nextCursor: nextOffset(offset, size, matching.length),
  };
}

import type {
  CallOutcome,
  DirectoryEntry,
  DirectorySearchResult,
  DirectoryWaitStatus,
  HistoryEntry,
  HistoryPageResult,
} from '../types';
import type {
  WireDirectoryEntry,
  WireDirectoryResult,
  WireDirectoryWaitStatus,
  WireHistoryEntry,
  WireHistoryKind,
  WireHistoryPage,
} from './contract';
import { count, fields, flag, guarded, list, nullable, oneOf, optional, text } from './wire';

const historyKind = oneOf<WireHistoryKind>(['outgoing', 'answered', 'missed', 'rejected']);
const waitStatus = oneOf<WireDirectoryWaitStatus>(['rate_limited', 'unavailable']);

const WAIT_STATUSES: Readonly<Record<WireDirectoryWaitStatus, DirectoryWaitStatus>> = {
  rate_limited: 'rate-limited',
  unavailable: 'unavailable',
};

function historyEntry(value: unknown): WireHistoryEntry {
  const source = fields(value);
  return {
    id: text(source.id),
    kind: historyKind(source.kind),
    peer: text(source.peer),
    displayName: nullable(text)(source.displayName),
    accountId: text(source.accountId),
    startedAtMs: count(source.startedAtMs),
    durationMs: count(source.durationMs),
    connected: flag(source.connected),
    reason: text(source.reason),
    sipStatus: nullable(count)(source.sipStatus),
  };
}

function historyPage(value: unknown): WireHistoryPage {
  const source = fields(value);
  return {
    entries: list(historyEntry)(source.entries),
    nextCursor: nullable(text)(source.nextCursor),
  };
}

function directoryEntry(value: unknown): WireDirectoryEntry {
  const source = fields(value);
  return {
    id: text(source.id),
    name: text(source.name),
    extensions: list(text)(source.extensions),
    email: nullable(text)(source.email),
    department: nullable(text)(source.department),
    avatar: optional(text)(source.avatar),
    source: text(source.source),
  };
}

function directoryResult(value: unknown): WireDirectoryResult {
  const source = fields(value);
  if (source.status === 'ok') {
    return {
      status: 'ok',
      entries: list(directoryEntry)(source.entries),
      nextCursor: nullable(text)(source.nextCursor),
    };
  }
  if (source.status === 'superseded') {
    return { status: 'superseded' };
  }
  return {
    status: waitStatus(source.status),
    retryAfterSecs: nullable(count)(source.retryAfterSecs),
  };
}

export function parseHistoryPage(value: unknown): WireHistoryPage | null {
  return guarded(historyPage, value);
}

export function parseDirectoryResult(value: unknown): WireDirectoryResult | null {
  return guarded(directoryResult, value);
}

function outcome(entry: WireHistoryEntry): CallOutcome {
  switch (entry.kind) {
    case 'answered':
      return 'answered';
    case 'missed':
      return 'missed';
    case 'rejected':
      return 'rejected';
    case 'outgoing':
      return entry.connected ? 'answered' : 'no-answer';
  }
}

export function toHistoryEntry(entry: WireHistoryEntry): HistoryEntry {
  return {
    id: entry.id,
    direction: entry.kind === 'outgoing' ? 'outgoing' : 'incoming',
    outcome: outcome(entry),
    party: { name: entry.displayName, number: entry.peer, extension: null },
    accountId: entry.accountId,
    startedAtMs: entry.startedAtMs,
    durationSeconds: Math.floor(entry.durationMs / 1000),
  };
}

export function toHistoryPage(page: WireHistoryPage): HistoryPageResult {
  return { entries: page.entries.map(toHistoryEntry), nextCursor: page.nextCursor };
}

export function newMissedCount(entries: readonly WireHistoryEntry[], seenUntilMs: number): number {
  return entries.filter((entry) => entry.kind === 'missed' && entry.startedAtMs > seenUntilMs)
    .length;
}

function toDirectoryEntry(entry: WireDirectoryEntry): DirectoryEntry {
  return {
    id: entry.id,
    name: entry.name,
    extension: entry.extensions[0] ?? null,
    mobile: null,
    email: entry.email,
    department: entry.department,
    title: null,
    shared: true,
    personal: false,
    favourite: false,
    extensions: entry.extensions,
    avatar: entry.avatar,
    source: entry.source,
  };
}

export function toDirectoryResult(result: WireDirectoryResult): DirectorySearchResult {
  switch (result.status) {
    case 'ok':
      return {
        status: 'ok',
        contacts: result.entries.map(toDirectoryEntry),
        nextCursor: result.nextCursor,
      };
    case 'superseded':
      return { status: 'superseded' };
    default:
      return { status: WAIT_STATUSES[result.status], retryAfterSecs: result.retryAfterSecs };
  }
}

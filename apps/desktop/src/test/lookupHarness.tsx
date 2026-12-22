import { render } from '@testing-library/react';
import { vi } from 'vitest';
import { App } from '../App';
import { MockBackend } from '../backend/mock/MockBackend';
import type {
  Contact,
  DirectoryEntry,
  DirectorySearchResult,
  HistoryEntry,
  HistoryPageResult,
} from '../backend/types';

export function renderApp(
  scenario: string,
  hash: string,
  prepare?: (backend: MockBackend) => void,
): MockBackend {
  window.location.hash = hash;
  const backend = new MockBackend(scenario);
  prepare?.(backend);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

export function historyEntry(id: string, overrides: Partial<HistoryEntry> = {}): HistoryEntry {
  return {
    id,
    direction: 'incoming',
    outcome: 'answered',
    party: { name: `Caller ${id}`, number: `10${id}`, extension: null },
    accountId: 'acc-sales-line',
    startedAtMs: 1_764_700_000_000 - Number(id.replace(/\D/g, '') || '0') * 60_000,
    durationSeconds: 65,
    ...overrides,
  };
}

export function page(
  entries: readonly HistoryEntry[],
  nextCursor: string | null = null,
): HistoryPageResult {
  return { entries, nextCursor };
}

export function person(
  id: string,
  name: string,
  overrides: Partial<DirectoryEntry> = {},
): DirectoryEntry {
  const base: Contact = {
    id,
    name,
    extension: '2001',
    mobile: null,
    email: `${id}@example.org`,
    department: 'Sales',
    title: null,
    shared: true,
    personal: false,
    favourite: false,
  };
  return { ...base, extensions: ['2001'], source: 'hail.example.org', avatar: null, ...overrides };
}

export function found(
  contacts: readonly DirectoryEntry[],
  nextCursor: string | null = null,
): DirectorySearchResult {
  return { status: 'ok', contacts, nextCursor };
}

export interface Deferred<T> {
  readonly promise: Promise<T>;
  resolve(value: T): void;
  reject(reason: unknown): void;
}

export function deferred<T>(): Deferred<T> {
  let resolve: (value: T) => void = () => undefined;
  let reject: (reason: unknown) => void = () => undefined;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

export function watchConsole(): ReturnType<typeof vi.spyOn>[] {
  return (['log', 'info', 'warn', 'error', 'debug'] as const).map((method) =>
    vi.spyOn(console, method).mockImplementation(() => undefined),
  );
}

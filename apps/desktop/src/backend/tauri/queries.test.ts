import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';

type MessageHandler = (message: unknown) => void;
type Json = Record<string, unknown>;

interface FakeChannel {
  onmessage: MessageHandler;
}

interface SubscribeArgs {
  readonly onMessage: FakeChannel;
}

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
  channels: [] as FakeChannel[],
  answers: new Map<string, unknown>(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: bridge.invoke,
  Channel: class {
    onmessage: MessageHandler = () => undefined;
  },
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: 'main' }),
}));

import { parseDirectoryResult, parseHistoryPage, toHistoryEntry } from './lookup';
import { TauriBackend } from './TauriBackend';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');

function fixture(name: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8'));
}

function snapshot(): Json {
  return fixture('snapshot-signed-in') as Json;
}

function isSubscribeArgs(args: unknown): args is SubscribeArgs {
  return typeof args === 'object' && args !== null && 'onMessage' in args;
}

function calls(command: string): unknown[] {
  return bridge.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
}

function settle(): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, 0);
  });
}

async function started(): Promise<TauriBackend> {
  const backend = new TauriBackend('main');
  await backend.start();
  await settle();
  return backend;
}

function send(message: unknown): void {
  const channel = bridge.channels[0];
  if (channel === undefined) {
    throw new Error('no channel');
  }
  channel.onmessage(message);
}

describe('history and directory wire', () => {
  it('reads the history page and directory fixtures of the client', () => {
    const page = parseHistoryPage(fixture('history-page'));
    expect(page?.entries.map((entry) => [entry.id, entry.kind])).toEqual([
      ['42', 'missed'],
      ['41', 'outgoing'],
    ]);
    expect(page?.nextCursor).toBe('1767222000000.41');
    const results = fixture('directory-results') as unknown[];
    expect(results.map((result) => parseDirectoryResult(result)?.status)).toEqual([
      'ok',
      'rate_limited',
      'unavailable',
      'superseded',
    ]);
  });

  it('reads a directory entry from a core without the picture field as having no picture', () => {
    const [ok] = fixture('directory-results') as Json[];
    const entries = (ok?.entries ?? []) as Json[];
    const older = entries.map((entry) => {
      const copy = { ...entry };
      delete copy.avatar;
      return copy;
    });
    const parsed = parseDirectoryResult({ ...ok, entries: older });
    const avatars = parsed?.status === 'ok' ? parsed.entries.map((entry) => entry.avatar) : [];
    expect(avatars).toEqual([null, null]);
    expect(parseDirectoryResult({ ...ok, entries: [{ ...entries[0], avatar: 5 }] })).toBeNull();
  });

  it('refuses pages and results of the wrong shape', () => {
    const page = fixture('history-page') as Json;
    expect(parseHistoryPage({ ...page, entries: [{ id: 1 }] })).toBeNull();
    expect(parseHistoryPage({ entries: [], nextCursor: 4 })).toBeNull();
    expect(parseDirectoryResult({ status: 'later', retryAfterSecs: 3 })).toBeNull();
    expect(parseDirectoryResult({ status: 'rate_limited', retryAfterSecs: -1 })).toBeNull();
  });

  it('maps each kind of call to a direction and an outcome', () => {
    const page = parseHistoryPage(fixture('history-page'));
    const base = page!.entries[0]!;
    const shown = (kind: string, connected: boolean) => {
      const parsed = parseHistoryPage({
        entries: [{ ...base, kind, connected }],
        nextCursor: null,
      });
      const entry = toHistoryEntry(parsed!.entries[0]!);
      return [entry.direction, entry.outcome];
    };
    expect(shown('missed', false)).toEqual(['incoming', 'missed']);
    expect(shown('answered', true)).toEqual(['incoming', 'answered']);
    expect(shown('rejected', false)).toEqual(['incoming', 'rejected']);
    expect(shown('outgoing', true)).toEqual(['outgoing', 'answered']);
    expect(shown('outgoing', false)).toEqual(['outgoing', 'no-answer']);
  });
});

describe('TauriBackend history and directory', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.channels = [];
    bridge.answers = new Map<string, unknown>([
      ['core_start', { status: 'running', dataDirReady: true }],
      ['history_page', fixture('history-page')],
    ]);
    bridge.invoke.mockImplementation((command, args) => {
      if (command === 'state_subscribe' && isSubscribeArgs(args)) {
        bridge.channels.push(args.onMessage);
        args.onMessage.onmessage({ type: 'snapshot', rev: 1, state: snapshot().state });
        return Promise.resolve(null);
      }
      if (bridge.answers.has(command)) {
        const answer = bridge.answers.get(command);
        return typeof answer === 'string'
          ? vi.fn<() => Promise<unknown>>().mockRejectedValue(answer)()
          : Promise.resolve(answer);
      }
      return Promise.reject(new Error(`unexpected ${command}`));
    });
  });

  it('loads the first page on a snapshot and counts missed calls after the seen mark', async () => {
    const backend = await started();
    expect(calls('history_page')).toEqual([{ cursor: null, search: null }]);
    const shown = backend.getSnapshot();
    expect(shown.history.map((entry) => entry.id)).toEqual(['42', '41']);
    expect(shown.history[0]?.party).toEqual({
      name: 'Ann Lee',
      number: 'sip:201@pbx.example',
      extension: null,
    });
    expect(shown.history[1]?.durationSeconds).toBe(95);
    expect(shown.newMissedCount).toBe(1);
    expect(shown.error).toBeNull();
  });

  it('reloads on a new history rev and recounts on a new seen mark alone', async () => {
    const backend = await started();
    send({
      type: 'slice',
      rev: 2,
      slice: 'history',
      value: { rev: 3, seenUntilMs: 1767225600000 },
    });
    await settle();
    expect(calls('history_page')).toHaveLength(1);
    expect(backend.getSnapshot().newMissedCount).toBe(0);
    send({
      type: 'slice',
      rev: 3,
      slice: 'history',
      value: { rev: 4, seenUntilMs: 1767225600000 },
    });
    await settle();
    expect(calls('history_page')).toHaveLength(2);
  });

  it('sends clear and seen to the core and shows a failure', async () => {
    bridge.answers.set('history_clear', null);
    bridge.answers.set('history_mark_seen', 'failed');
    const backend = await started();
    backend.actions.clearHistory();
    backend.actions.markHistorySeen();
    await settle();
    expect(calls('history_clear')).toEqual([undefined]);
    expect(calls('history_mark_seen')).toEqual([undefined]);
    expect(backend.getSnapshot().error).toEqual({ code: 'core-failed', detail: 'failed' });
  });

  it('pages history and deletes an entry by id', async () => {
    bridge.answers.set('history_delete', null);
    const backend = await started();
    const page = await backend.historyPage({ cursor: '1767222000000.41', search: 'ann' });
    expect(calls('history_page').at(-1)).toEqual({ cursor: '1767222000000.41', search: 'ann' });
    expect(page.nextCursor).toBe('1767222000000.41');
    expect(page.entries[0]?.outcome).toBe('missed');
    await backend.deleteHistoryEntry('42');
    expect(calls('history_delete')).toEqual([{ id: '42' }]);
    bridge.answers.set('history_page', { entries: 'none' });
    await expect(backend.historyPage({ cursor: null, search: null })).rejects.toThrow(
      'history_page returned an unexpected payload',
    );
  });

  it('searches the directory and names every outcome', async () => {
    const backend = await started();
    const [ok, limited, unavailable, superseded] = fixture('directory-results') as unknown[];
    bridge.answers.set('directory_search', ok);
    const page = await backend.searchDirectory({ text: 'ann', cursor: null, limit: 20 });
    expect(calls('directory_search')).toEqual([{ text: 'ann', cursor: null, limit: 20 }]);
    expect(page).toEqual({
      status: 'ok',
      nextCursor: 'opaque-2',
      contacts: [
        {
          id: 'u1',
          name: 'Ann Lee',
          extension: '201',
          mobile: null,
          email: 'ann@example.org',
          department: null,
          title: null,
          shared: true,
          personal: false,
          favourite: false,
          extensions: ['201'],
          source: 'https://hail.example.org',
          avatar: 'h0123456789abcdef',
        },
        {
          id: 'u2',
          name: 'Bo Chen',
          extension: null,
          mobile: null,
          email: null,
          department: 'Support',
          title: null,
          shared: true,
          personal: false,
          favourite: false,
          extensions: [],
          source: 'https://hail.example.org',
          avatar: null,
        },
      ],
    });
    bridge.answers.set('directory_search', limited);
    expect(await backend.searchDirectory({ text: 'a', cursor: null, limit: null })).toEqual({
      status: 'rate-limited',
      retryAfterSecs: 7,
    });
    bridge.answers.set('directory_search', unavailable);
    expect(await backend.searchDirectory({ text: 'a', cursor: null, limit: null })).toEqual({
      status: 'unavailable',
      retryAfterSecs: null,
    });
    bridge.answers.set('directory_search', superseded);
    expect(await backend.searchDirectory({ text: 'a', cursor: null, limit: null })).toEqual({
      status: 'superseded',
    });
    bridge.answers.set('directory_search', 'not_signed_in');
    await expect(backend.searchDirectory({ text: 'a', cursor: null, limit: null })).rejects.toBe(
      'not_signed_in',
    );
  });
});

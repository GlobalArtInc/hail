import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';

type MessageHandler = (message: unknown) => void;

interface FakeChannel {
  onmessage: MessageHandler;
}

interface SubscribeArgs {
  readonly onMessage: FakeChannel;
}

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
  channels: [] as FakeChannel[],
  label: 'main',
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: bridge.invoke,
  Channel: class {
    onmessage: MessageHandler = () => undefined;
  },
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: bridge.label }),
}));

import { MockBackend } from '../mock/MockBackend';
import { TauriBackend } from './TauriBackend';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');
const RUNNING = { status: 'running', dataDirReady: true };

function fixture(name: string): Record<string, unknown> {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8')) as Record<
    string,
    unknown
  >;
}

function withRev(name: string, rev: number): Record<string, unknown> {
  return { ...fixture(name), rev };
}

function isSubscribeArgs(args: unknown): args is SubscribeArgs {
  return typeof args === 'object' && args !== null && 'onMessage' in args;
}

function answer(first: unknown): void {
  bridge.invoke.mockImplementation((command, args) => {
    if (command === 'core_start') {
      return Promise.resolve(RUNNING);
    }
    if (command === 'history_page') {
      return Promise.resolve({ entries: [], nextCursor: null });
    }
    if (command === 'state_subscribe' && isSubscribeArgs(args)) {
      bridge.channels.push(args.onMessage);
      args.onMessage.onmessage(first);
      return Promise.resolve(null);
    }
    return Promise.reject(new Error(`unexpected ${command}`));
  });
}

function channel(index: number): FakeChannel {
  const found = bridge.channels[index];
  if (found === undefined) {
    throw new Error(`no channel ${index}`);
  }
  return found;
}

function subscriptions(): number {
  return bridge.invoke.mock.calls.filter(([command]) => command === 'state_subscribe').length;
}

describe('TauriBackend', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.channels = [];
    bridge.label = 'main';
  });

  it('starts the core and shows the first snapshot of the state stream', async () => {
    answer(fixture('snapshot-signed-in'));
    const backend = new TauriBackend();
    await backend.start();
    expect(bridge.invoke.mock.calls[0]).toEqual(['core_start']);
    const snapshot = backend.getSnapshot();
    expect(snapshot.core).toEqual(RUNNING);
    expect(snapshot.secretStore).toEqual({
      kind: 'login-keychain',
      backend: 'login_keychain',
      reason: null,
    });
    expect(snapshot.session).toBe('signed-in');
    expect(snapshot.devMode).toBe(true);
    expect(snapshot.server).toBe('unreachable');
    expect(snapshot.accounts.map((account) => [account.kind, account.status])).toEqual([
      ['provisioned', 'registered'],
      ['personal', 'waiting-network'],
      ['personal', 'off-by-policy'],
      ['provisioned', 'failed'],
    ]);
    expect(snapshot.accounts[0]?.serverLabel).toBe('hail.example.org');
    expect(snapshot.settings.personalAccountsAllowed).toBe(true);
    expect(snapshot.audio.inputs).toEqual([{ id: 'mic', name: 'Desk Microphone' }]);
    expect(snapshot.audio.inputId).toBe('mic');
    expect(snapshot.audio.outputId).toBe('speakers');
    expect(snapshot.error).toBeNull();
  });

  it('names the secret store from the first snapshot for the banner', async () => {
    answer(fixture('snapshot-first-run'));
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().secretStore).toEqual({
      kind: 'ephemeral',
      backend: 'ephemeral',
      reason: 'missing_entitlement',
    });
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
  });

  it('applies the next rev and drops a rev it has already seen', async () => {
    answer(fixture('snapshot-signed-in'));
    const backend = new TauriBackend();
    await backend.start();
    channel(0).onmessage(withRev('slice-sign-in', 13));
    expect(backend.getSnapshot().signIn.step).toBe('challenge-error');
    expect(backend.getSnapshot().signIn.domain).toBe('hail.example.org');
    channel(0).onmessage({ ...fixture('slice-accounts'), rev: 13, value: [] });
    expect(backend.getSnapshot().accounts).toHaveLength(4);
    expect(subscriptions()).toBe(1);
  });

  it('subscribes again when a rev is missing and ignores the old channel', async () => {
    answer(fixture('snapshot-first-run'));
    const backend = new TauriBackend();
    await backend.start();
    expect(subscriptions()).toBe(1);
    channel(0).onmessage(withRev('slice-accounts', 3));
    await vi.waitFor(() => {
      expect(subscriptions()).toBe(2);
    });
    expect(backend.getSnapshot().accounts).toHaveLength(0);
    channel(0).onmessage(withRev('snapshot-signed-in', 40));
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
    channel(1).onmessage(withRev('snapshot-signed-in', 4));
    expect(backend.getSnapshot().session).toBe('signed-in');
  });

  it('flags a malformed message and starts over from a fresh snapshot', async () => {
    answer(fixture('snapshot-first-run'));
    const backend = new TauriBackend();
    await backend.start();
    channel(0).onmessage({ type: 'slice', rev: 2, slice: 'core', value: { status: 'weird' } });
    expect(backend.getSnapshot().error).toEqual({ code: 'core-event-invalid', detail: null });
    await vi.waitFor(() => {
      expect(subscriptions()).toBe(2);
    });
  });

  it('does not loop when the first snapshot is malformed', async () => {
    answer({ type: 'snapshot', rev: 1, state: {} });
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().error?.code).toBe('core-event-invalid');
    expect(subscriptions()).toBe(1);
  });

  it('surfaces a failed start instead of swallowing it', async () => {
    bridge.invoke.mockRejectedValue(new Error('no data dir'));
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().core.status).toBe('failed');
    expect(backend.getSnapshot().error).toEqual({ code: 'core-failed', detail: 'no data dir' });
  });

  it('reports typed command error codes as the failure detail', async () => {
    bridge.invoke.mockRejectedValue('stopping');
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().error).toEqual({ code: 'core-failed', detail: 'stopping' });
  });

  it('keeps the running core when only the subscription fails', async () => {
    bridge.invoke.mockResolvedValueOnce(RUNNING).mockRejectedValueOnce('unavailable');
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().core).toEqual(RUNNING);
    expect(backend.getSnapshot().error).toEqual({ code: 'core-failed', detail: 'unavailable' });
  });

  it('reports unavailable actions visibly', async () => {
    answer(fixture('snapshot-first-run'));
    const backend = new TauriBackend();
    await backend.start();
    backend.actions.toggleFavourite('u1');
    expect(backend.getSnapshot().error).toEqual({
      code: 'not-available',
      detail: 'toggleFavourite',
    });
    backend.actions.dismissError();
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('does not start the core from the incoming-call window', async () => {
    bridge.label = 'incoming';
    bridge.invoke.mockResolvedValue(null);
    const backend = new TauriBackend();
    await backend.start();
    expect(bridge.invoke.mock.calls.map(([command]) => command)).toEqual(['incoming_subscribe']);
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('ignores a core start that settles after stop and never subscribes', async () => {
    let settle: (value: unknown) => void = () => undefined;
    bridge.invoke.mockReturnValue(
      new Promise((resolve) => {
        settle = resolve;
      }),
    );
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await backend.stop();
    settle(RUNNING);
    await starting;
    expect(backend.getSnapshot().core.status).toBe('starting');
    expect(subscriptions()).toBe(0);
  });

  it('ignores a core start failure that arrives after stop', async () => {
    let fail: (reason: unknown) => void = () => undefined;
    bridge.invoke.mockReturnValue(
      new Promise((_resolve, reject) => {
        fail = reject;
      }),
    );
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await backend.stop();
    fail('failed');
    await starting;
    expect(backend.getSnapshot().core.status).toBe('starting');
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('ignores messages delivered after the backend stopped', async () => {
    answer(fixture('snapshot-first-run'));
    const backend = new TauriBackend('main');
    await backend.start();
    await backend.stop();
    channel(0).onmessage(withRev('snapshot-signed-in', 2));
    channel(0).onmessage({ type: 'nonsense' });
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('listens only to the subscription of its latest start', async () => {
    answer(fixture('snapshot-first-run'));
    const backend = new TauriBackend('main');
    await backend.start();
    await backend.start();
    channel(0).onmessage(withRev('snapshot-signed-in', 5));
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
    channel(1).onmessage(withRev('snapshot-signed-in', 5));
    expect(backend.getSnapshot().session).toBe('signed-in');
  });
});

describe('Tauri contract', () => {
  it('exposes every mock action so the real backend never silently lacks one', () => {
    const mockActions = Object.keys(new MockBackend('ready').actions).sort();
    const tauriActions = Object.keys(new TauriBackend('main').actions).sort();
    expect(tauriActions).toEqual(mockActions);
  });
});

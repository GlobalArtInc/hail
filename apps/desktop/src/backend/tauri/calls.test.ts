import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';

type MessageHandler = (message: unknown) => void;

interface FakeChannel {
  onmessage: MessageHandler;
}

interface Pending {
  readonly command: string;
  readonly args: unknown;
  resolve(value: unknown): void;
  reject(reason: unknown): void;
}

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
  channels: [] as FakeChannel[],
  pending: [] as Pending[],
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

import { MAX_DTMF_DIGITS } from './callContract';
import { TauriBackend } from './TauriBackend';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');
const PARTY = { name: 'Ana', number: '201', extension: null };

function fixture(name: string, rev: number): Record<string, unknown> {
  const parsed = JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8')) as Record<
    string,
    unknown
  >;
  return { ...parsed, rev };
}

interface ChannelArgs {
  readonly onMessage: FakeChannel;
}

function hasChannel(args: unknown): args is ChannelArgs {
  return typeof args === 'object' && args !== null && 'onMessage' in args;
}

function serve(): void {
  bridge.invoke.mockImplementation((command, args) => {
    if (command === 'core_start') {
      return Promise.resolve({ status: 'running', dataDirReady: true });
    }
    if (command === 'history_page') {
      return Promise.resolve({ entries: [], nextCursor: null });
    }
    if ((command === 'state_subscribe' || command === 'incoming_subscribe') && hasChannel(args)) {
      bridge.channels.push(args.onMessage);
      return Promise.resolve(null);
    }
    return new Promise((resolve, reject) => {
      bridge.pending.push({ command, args, resolve, reject });
    });
  });
}

function sent(): readonly (readonly [string, unknown])[] {
  return bridge.pending.map((entry) => [entry.command, entry.args] as const);
}

function settle(index: number, outcome: string): Promise<void> {
  const entry = bridge.pending[index];
  if (entry === undefined) {
    throw new Error(`no command ${index}`);
  }
  if (outcome === 'ok') {
    entry.resolve(null);
  } else {
    entry.reject(outcome);
  }
  return new Promise((done) => {
    setTimeout(done, 0);
  });
}

function withMedia(media: Readonly<Record<string, string>>, rev: number): Record<string, unknown> {
  const message = fixture('slice-calls', rev);
  const calls = message.value as readonly Record<string, unknown>[];
  return {
    ...message,
    value: calls.map((call) => ({ ...call, media: media[String(call.id)] ?? call.media })),
  };
}

function dtmfSent(backend: TauriBackend, callId: string): string | undefined {
  return backend.getSnapshot().calls.find((call) => call.id === callId)?.dtmfSent;
}

async function calling(): Promise<TauriBackend> {
  const backend = new TauriBackend('main');
  await backend.start();
  const stream = bridge.channels[0];
  stream?.onmessage(fixture('snapshot-signed-in', 12));
  stream?.onmessage(fixture('slice-calls', 13));
  return backend;
}

beforeEach(() => {
  bridge.invoke.mockReset();
  bridge.channels = [];
  bridge.pending = [];
  bridge.label = 'main';
  serve();
});

describe('call actions of the Tauri backend', () => {
  it('sends each action as its own command with its arguments', async () => {
    const backend = await calling();
    const { actions } = backend;
    actions.placeCall('line-1', PARTY);
    actions.answer('7');
    actions.decline('8');
    actions.hangUp('5');
    actions.toggleHold('4');
    actions.toggleMute('4');
    actions.sendDtmf('4', '#');
    actions.transferNow('4', PARTY);
    actions.transferTalkFirst('5', PARTY);
    actions.completeTransfer();
    actions.setDoNotDisturb(true);
    expect(sent()).toEqual([
      ['call_dial', { accountId: 'line-1', target: '201' }],
      ['call_answer', { callId: '7' }],
      ['call_decline', { callId: '8' }],
      ['call_hangup', { callId: '5' }],
      ['call_resume', { callId: '4' }],
      ['call_set_mute', { callId: '4', muted: false }],
      ['call_dtmf', { callId: '4', digits: '#' }],
      ['call_transfer_blind', { callId: '4', target: '201' }],
      ['call_consult_start', { callId: '5', accountId: 'line-1', target: '201' }],
      ['call_transfer_complete', { callId: '4' }],
      ['call_set_dnd', { enabled: true }],
    ]);
  });

  it('holds a live call, cancels a consultation and keeps the focus local', async () => {
    const backend = await calling();
    backend.actions.toggleHold('5');
    backend.actions.cancelTransfer();
    expect(sent()).toEqual([
      ['call_hold', { callId: '5' }],
      ['call_consult_cancel', { callId: '4' }],
    ]);
    expect(backend.getSnapshot().focusedCallId).toBe('5');
    backend.actions.focusCall('4');
    expect(backend.getSnapshot().focusedCallId).toBe('4');
    backend.actions.focusCall('99');
    expect(backend.getSnapshot().focusedCallId).toBe('4');
    expect(sent()).toHaveLength(2);
  });

  it('sends no second command while the first one runs', async () => {
    const backend = await calling();
    backend.actions.hangUp('4');
    backend.actions.hangUp('4');
    backend.actions.answer('7');
    backend.actions.decline('7');
    backend.actions.placeCall('line-1', PARTY);
    backend.actions.placeCall('line-1', PARTY);
    expect(sent().map(([command]) => command)).toEqual(['call_hangup', 'call_answer', 'call_dial']);
    await settle(0, 'ok');
    backend.actions.hangUp('4');
    expect(sent().map(([command]) => command)).toEqual([
      'call_hangup',
      'call_answer',
      'call_dial',
      'call_hangup',
    ]);
  });

  it('queues keypad digits behind a running one and echoes what was sent', async () => {
    const backend = await calling();
    backend.actions.sendDtmf('4', '1');
    backend.actions.sendDtmf('4', '2');
    backend.actions.sendDtmf('4', 'x');
    backend.actions.sendDtmf('4', 'E');
    backend.actions.sendDtmf('4', '3');
    expect(sent()).toEqual([['call_dtmf', { callId: '4', digits: '1' }]]);
    await settle(0, 'ok');
    expect(sent()[1]).toEqual(['call_dtmf', { callId: '4', digits: '23' }]);
    await settle(1, 'ok');
    expect(dtmfSent(backend, '4')).toBe('123');
  });

  it('queues at most the digits one command carries', async () => {
    const backend = await calling();
    for (let typed = 0; typed <= MAX_DTMF_DIGITS + 2; typed += 1) {
      backend.actions.sendDtmf('4', '9');
    }
    await settle(0, 'ok');
    expect(sent()[1]).toEqual(['call_dtmf', { callId: '4', digits: '9'.repeat(MAX_DTMF_DIGITS) }]);
  });

  it('neither echoes nor sends the digits queued behind a refused one', async () => {
    const backend = await calling();
    backend.actions.sendDtmf('4', '1');
    backend.actions.sendDtmf('4', '2');
    await settle(0, 'refused');
    expect(sent()).toHaveLength(1);
    expect(dtmfSent(backend, '4')).toBe('');
    expect(backend.getSnapshot().error).toEqual({ code: 'command-failed', detail: 'refused' });
    backend.actions.sendDtmf('4', '3');
    await settle(1, 'ok');
    expect(sent()).toEqual([
      ['call_dtmf', { callId: '4', digits: '1' }],
      ['call_dtmf', { callId: '4', digits: '3' }],
    ]);
    expect(dtmfSent(backend, '4')).toBe('3');
  });

  it('sends no hold or resume while one is pending', async () => {
    const backend = await calling();
    bridge.channels[0]?.onmessage(withMedia({ '4': 'resume_pending', '5': 'hold_pending' }, 14));
    backend.actions.toggleHold('4');
    backend.actions.toggleHold('5');
    expect(sent()).toEqual([]);
  });

  it('drops what a command reports after stop', async () => {
    const backend = await calling();
    backend.actions.hangUp('4');
    await backend.stop();
    await settle(0, 'refused');
    expect(backend.getSnapshot().error).toBeNull();
  });

  it.each(['not_found', 'refused', 'invalid_argument', 'unavailable'])(
    'shows a refusal with %s',
    async (code) => {
      const backend = await calling();
      backend.actions.hangUp('4');
      await settle(0, code);
      expect(backend.getSnapshot().error).toEqual({ code: 'command-failed', detail: code });
    },
  );

  it.each(['cancelled', 'busy'])('stays quiet about a %s command', async (code) => {
    const backend = await calling();
    backend.actions.hangUp('4');
    await settle(0, code);
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('sends the answer to a transfer request that the far end made', async () => {
    const backend = await calling();
    backend.actions.acceptTransferRequest('2');
    backend.actions.rejectTransferRequest('2');
    backend.actions.rejectTransferRequest('3');
    expect(sent()).toEqual([
      ['call_transfer_request_accept', { transferId: '2' }],
      ['call_transfer_request_reject', { transferId: '3' }],
    ]);
  });

  it.each([
    [
      'dial',
      (backend: TauriBackend) => {
        backend.actions.placeCall('line-1', PARTY);
      },
    ],
    [
      'blind transfer',
      (backend: TauriBackend) => {
        backend.actions.transferNow('4', PARTY);
      },
    ],
    [
      'consultation',
      (backend: TauriBackend) => {
        backend.actions.transferTalkFirst('4', PARTY);
      },
    ],
  ])(
    'reports a target the core refuses for a %s apart from the banner errors',
    async (_name, send) => {
      const backend = await calling();
      send(backend);
      await settle(0, 'invalid_argument');
      expect(backend.getSnapshot().error).toEqual({ code: 'invalid-target', detail: null });
    },
  );

  it('never dials from an account that is not registered', async () => {
    const backend = await calling();
    for (const account of ['9f1c2a7d0b3e4f5a6b7c8d9e0f1a2b3c', 'gone']) {
      backend.actions.placeCall(account, PARTY);
      expect(backend.getSnapshot().error).toEqual({ code: 'account-unavailable', detail: null });
    }
    expect(sent()).toEqual([]);
  });

  it('maps the calls part into the snapshot', async () => {
    const backend = await calling();
    const snapshot = backend.getSnapshot();
    expect(snapshot.calls.map((call) => [call.id, call.phase, call.muted])).toEqual([
      ['4', 'consult-waiting', true],
      ['5', 'ringing', false],
    ]);
    expect(snapshot.transfer).toEqual({ originalCallId: '4', consultCallId: '5' });
    expect(snapshot.settings.doNotDisturb).toBe(false);
    bridge.channels[0]?.onmessage({ type: 'slice', rev: 14, slice: 'doNotDisturb', value: true });
    expect(backend.getSnapshot().settings.doNotDisturb).toBe(true);
  });
});

describe('incoming-call window', () => {
  it('subscribes to its own channel and answers only through its commands', async () => {
    bridge.label = 'incoming';
    const backend = new TauriBackend();
    await backend.start();
    expect(bridge.invoke.mock.calls.map(([command]) => command)).toEqual(['incoming_subscribe']);
    bridge.channels[0]?.onmessage({
      type: 'incoming',
      rev: 9,
      calls: [{ callId: '12', name: null, number: '201', accountLabel: 'Office', waiting: true }],
    });
    expect(backend.getSnapshot().incoming).toEqual([
      {
        id: '12',
        party: { name: null, number: '201', extension: null },
        accountId: '',
        accountLabel: 'Office',
        waiting: true,
      },
    ]);
    bridge.channels[0]?.onmessage({ type: 'incoming', rev: 8, calls: [] });
    expect(backend.getSnapshot().incoming).toHaveLength(1);
    backend.actions.answer('12');
    backend.actions.answer('12');
    expect(sent()).toEqual([['call_answer', { callId: '12' }]]);
    bridge.channels[0]?.onmessage({ type: 'incoming', rev: 11, calls: [] });
    expect(backend.getSnapshot().incoming).toEqual([]);
  });
});

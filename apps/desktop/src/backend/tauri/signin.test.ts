import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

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
  channel: null as FakeChannel | null,
  pending: new Map<string, (error: unknown) => void>(),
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

import { TauriBackend } from './TauriBackend';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');
const SECRET = 'pw-sentinel-8841';

function fixture(name: string): Json {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8')) as Json;
}

function isSubscribeArgs(args: unknown): args is SubscribeArgs {
  return typeof args === 'object' && args !== null && 'onMessage' in args;
}

function deliver(message: Json): void {
  if (bridge.channel === null) {
    throw new Error('not subscribed');
  }
  bridge.channel.onmessage(message);
}

function signInSlice(rev: number, value: Json): Json {
  return { type: 'slice', rev, slice: 'signIn', value };
}

function signInOf(name: string): Json {
  return fixture(name).value as Json;
}

async function started(first: Json): Promise<TauriBackend> {
  bridge.invoke.mockImplementation((command, args) => {
    if (command === 'core_start') {
      return Promise.resolve({ status: 'running', dataDirReady: true });
    }
    if (command === 'state_subscribe' && isSubscribeArgs(args)) {
      bridge.channel = args.onMessage;
      args.onMessage.onmessage(first);
      return Promise.resolve(null);
    }
    return new Promise((_resolve, reject) => {
      bridge.pending.set(command, reject);
    });
  });
  const backend = new TauriBackend('main');
  await backend.start();
  return backend;
}

function sent(): readonly unknown[][] {
  return bridge.invoke.mock.calls.filter(
    ([command]) =>
      command !== 'core_start' && command !== 'state_subscribe' && command !== 'history_page',
  );
}

async function refuse(command: string, error: unknown): Promise<void> {
  const reject = bridge.pending.get(command);
  if (reject === undefined) {
    throw new Error(`${command} was not sent`);
  }
  reject(error);
  await new Promise((resolve) => {
    setTimeout(resolve, 0);
  });
}

describe('TauriBackend sign-in actions', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.channel = null;
    bridge.pending.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('sends each action as its command with only the arguments the bridge takes', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    backend.actions.submitAddress('alice@example.org');
    backend.actions.chooseSignInMethod('sso');
    backend.actions.signInBack();
    backend.actions.signInRestart();
    backend.actions.continueWithoutServer();
    backend.actions.signOut();
    backend.actions.dismissRevoked();
    backend.actions.retryRegistration();
    expect(sent()).toEqual([
      ['signin_discover', { address: 'alice@example.org' }],
      ['signin_choose_method', { methodId: 'sso' }],
      ['signin_back'],
      ['signin_restart'],
      ['signin_skip'],
      ['session_sign_out'],
      ['session_ack_revoked'],
      ['accounts_retry'],
    ]);
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('answers only the fields of the shown step and keeps no value of the answer', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    deliver(signInSlice(2, signInOf('slice-sign-in')));
    backend.actions.submitChallenge({ username: 'alice', password: SECRET, pin: 'stale-step' });
    expect(sent()).toEqual([
      ['signin_answer', { stepId: 'step-2', values: { username: 'alice', password: SECRET } }],
    ]);
    await refuse('signin_answer', 'invalid_argument');
    expect(backend.getSnapshot().error).toEqual({
      code: 'command-failed',
      detail: 'invalid_argument',
    });
    expect(JSON.stringify(backend.getSnapshot())).not.toContain(SECRET);
  });

  it('sends nothing and shows nothing for an answer while no step is shown', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    backend.actions.submitChallenge({ password: SECRET });
    expect(sent()).toEqual([]);
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('treats cancelled, busy and refused as expected and shows other failures by code', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    backend.actions.chooseSignInMethod('sso');
    await refuse('signin_choose_method', 'cancelled');
    expect(backend.getSnapshot().error).toBeNull();
    backend.actions.submitAddress('alice@example.org');
    await refuse('signin_discover', 'busy');
    expect(backend.getSnapshot().error).toBeNull();
    backend.actions.signInBack();
    await refuse('signin_back', 'refused');
    expect(backend.getSnapshot().error).toBeNull();
    backend.actions.signInRestart();
    await refuse('signin_restart', 'invalid_argument');
    expect(backend.getSnapshot().error).toEqual({
      code: 'command-failed',
      detail: 'invalid_argument',
    });
    backend.actions.dismissError();
    backend.actions.signOut();
    await refuse('session_sign_out', new Error(`failed near ${SECRET}`));
    expect(backend.getSnapshot().error).toEqual({ code: 'command-failed', detail: 'failed' });
  });
});

describe('TauriBackend sign-in state', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.channel = null;
    bridge.pending.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('keeps every failure apart and never folds rejected into notfound', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    const methods = signInOf('slice-sign-in-timed-out');
    const cases = [
      ['methods', 'timed_out', 'methods', 'timed-out'],
      ['methods', 'rejected', 'methods', 'rejected'],
      ['methods', 'needs_update', 'methods', 'needs-update'],
      ['failed', 'rejected', 'address', 'rejected'],
      ['failed', 'timed_out', 'address', 'timed-out'],
      ['failed', 'not_found', 'notfound', 'not-found'],
      ['failed', 'unavailable', 'offline', 'unavailable'],
    ] as const;
    let rev = 2;
    for (const [step, failure, shown, kept] of cases) {
      deliver(signInSlice(rev, { ...methods, step, failure }));
      rev += 1;
      expect(backend.getSnapshot().signIn.step).toBe(shown);
      expect(backend.getSnapshot().signIn.failure).toBe(kept);
    }
  });

  it('keeps a choice field with its options and every required flag', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    deliver(signInSlice(2, signInOf('slice-sign-in')));
    const fields = backend.getSnapshot().signIn.challenge?.fields ?? [];
    expect(fields.map((field) => [field.name, field.kind, field.required])).toEqual([
      ['username', 'text', true],
      ['password', 'secret', true],
      ['code', 'code', false],
      ['team', 'choice', true],
    ]);
    expect(fields[3]?.options).toEqual([{ value: 'sales', label: 'Sales' }]);
    expect(backend.getSnapshot().signIn.busy).toBe(true);
  });

  it('turns the seconds left of a locked step into a deadline taken on arrival', async () => {
    const now = vi.spyOn(Date, 'now').mockReturnValue(1_000_000);
    const backend = await started(fixture('snapshot-first-run'));
    deliver({ ...fixture('slice-sign-in-locked'), rev: 2 });
    expect(backend.getSnapshot().signIn).toMatchObject({
      step: 'challenge',
      failure: 'unavailable',
      busy: true,
      retryAtMs: 1_042_000,
    });
    now.mockReturnValue(1_005_000);
    deliver({ ...fixture('slice-accounts'), rev: 3 });
    expect(backend.getSnapshot().signIn.retryAtMs).toBe(1_042_000);
    deliver(signInSlice(4, { ...signInOf('slice-sign-in-locked'), retryAfterSecs: 37 }));
    expect(backend.getSnapshot().signIn.retryAtMs).toBe(1_042_000);
    const unlocked = signInOf('slice-sign-in-locked');
    delete unlocked.retryAfterSecs;
    deliver(signInSlice(5, { ...unlocked, busy: false, failure: null }));
    expect(backend.getSnapshot().signIn).toMatchObject({ busy: false, retryAtMs: null });
  });

  it('shows a registering account as registering', async () => {
    const backend = await started(fixture('snapshot-first-run'));
    const accounts = fixture('slice-accounts');
    const listed = accounts.value as Json[];
    deliver({
      ...accounts,
      rev: 2,
      value: listed.map((entry) => ({ ...entry, status: 'registering' })),
    });
    expect(backend.getSnapshot().accounts.map((entry) => entry.status)).toEqual([
      'registering',
      'registering',
      'registering',
      'registering',
    ]);
  });

  it('names the secret store kind the banner needs', async () => {
    const cases = [
      ['ephemeral', 'missing_entitlement', 'ephemeral'],
      ['memory', null, 'ephemeral'],
      ['login_keychain', null, 'login-keychain'],
      ['data_protection_keychain', null, 'system'],
      ['secret_service', null, 'system'],
    ] as const;
    for (const [store, reason, kind] of cases) {
      bridge.invoke.mockReset();
      const first = fixture('snapshot-first-run');
      const state = first.state as Json;
      const backend = await started({
        ...first,
        state: { ...state, secretStore: { backend: store, reason } },
      });
      expect(backend.getSnapshot().secretStore).toEqual({ kind, backend: store, reason });
    }
  });
});

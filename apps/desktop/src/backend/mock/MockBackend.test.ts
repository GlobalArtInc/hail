import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SIGN_IN_STEP_KEYS, SCENARIO_KEYS } from '../../screens/devtools/labels';
import { parseCoreEvent, parseCoreStatus } from '../tauri/contract';
import { TAURI_ACTION_NAMES } from '../tauri/TauriBackend';
import { partyFromContact } from '../party';
import { CONTACTS, MARCUS, PRIYA, SALES_LINE_ID } from './fixtures';
import { MockBackend } from './MockBackend';
import { SCENARIOS } from './scenarios';

function contactByName(name: string) {
  const found = CONTACTS.find((contact) => contact.name === name);
  if (found === undefined) {
    throw new Error(name);
  }
  return found;
}

describe('MockBackend calls', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('rings, connects and ticks the timer', async () => {
    const backend = new MockBackend('ready');
    await backend.start();
    backend.actions.placeCall(SALES_LINE_ID, MARCUS);
    expect(backend.getSnapshot().calls[0]?.phase).toBe('ringing');
    vi.advanceTimersByTime(1500);
    expect(backend.getSnapshot().calls[0]?.phase).toBe('talking');
    vi.advanceTimersByTime(3000);
    expect(backend.getSnapshot().calls[0]?.elapsedSeconds).toBe(3);
    await backend.stop();
  });

  it('holds the current call when a second one is placed and resumes the survivor', () => {
    const backend = new MockBackend('call');
    backend.actions.placeCall(SALES_LINE_ID, PRIYA);
    const [first, second] = backend.getSnapshot().calls;
    expect(first?.phase).toBe('held');
    expect(second?.phase).toBe('ringing');
    backend.actions.hangUp(second?.id ?? '');
    expect(backend.getSnapshot().calls).toHaveLength(1);
    expect(backend.getSnapshot().calls[0]?.phase).toBe('talking');
    expect(backend.getSnapshot().history[0]?.outcome).toBe('no-answer');
  });

  it('toggles mute and records DTMF digits', () => {
    const backend = new MockBackend('call');
    const id = backend.getSnapshot().calls[0]?.id ?? '';
    backend.actions.toggleMute(id);
    backend.actions.sendDtmf(id, '1');
    backend.actions.sendDtmf(id, '#');
    expect(backend.getSnapshot().calls[0]?.muted).toBe(true);
    expect(backend.getSnapshot().calls[0]?.dtmfSent).toBe('1#');
  });

  it('answers an incoming call by holding the current one', () => {
    const backend = new MockBackend('incoming-waiting');
    const incomingId = backend.getSnapshot().incoming[0]?.id ?? '';
    backend.actions.answer(incomingId);
    const snapshot = backend.getSnapshot();
    expect(snapshot.incoming).toHaveLength(0);
    expect(snapshot.calls.map((call) => call.phase)).toEqual(['held', 'talking']);
  });

  it('runs a talk-first transfer to completion and can cancel it', () => {
    const backend = new MockBackend('call');
    const original = backend.getSnapshot().calls[0]?.id ?? '';
    backend.actions.transferTalkFirst(original, partyFromContact(contactByName('Priya Nair')));
    expect(backend.getSnapshot().transfer).not.toBeNull();
    expect(backend.getSnapshot().calls.map((call) => call.phase)).toEqual([
      'consult-waiting',
      'talking',
    ]);
    backend.actions.cancelTransfer();
    expect(backend.getSnapshot().transfer).toBeNull();
    expect(backend.getSnapshot().calls.map((call) => call.phase)).toEqual(['talking']);

    backend.actions.transferTalkFirst(original, partyFromContact(contactByName('Priya Nair')));
    backend.actions.completeTransfer();
    expect(backend.getSnapshot().calls).toHaveLength(0);
  });
});

describe('MockBackend sign-in', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('walks address, methods, password and provisioning to a signed-in session', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('ana.ribeiro@example.com');
    expect(backend.getSnapshot().signIn.step).toBe('resolving');
    vi.advanceTimersByTime(600);
    expect(backend.getSnapshot().signIn.step).toBe('methods');
    backend.actions.chooseSignInMethod('hail');
    expect(backend.getSnapshot().signIn.step).toBe('challenge');
    backend.actions.submitChallenge({ username: 'ana', password: 'right' });
    expect(backend.getSnapshot().signIn.step).toBe('provisioning');
    vi.advanceTimersByTime(3000);
    expect(backend.getSnapshot().session).toBe('signed-in');
    expect(backend.getSnapshot().accounts.length).toBeGreaterThan(0);
  });

  it('reports a wrong password and a locked account without signing in', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('example.com');
    vi.advanceTimersByTime(600);
    backend.actions.chooseSignInMethod('hail');
    backend.actions.submitChallenge({ password: 'wrong' });
    expect(backend.getSnapshot().signIn.step).toBe('challenge-error');
    backend.actions.submitChallenge({ password: 'locked' });
    expect(backend.getSnapshot().signIn.step).toBe('locked');
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
  });

  it('refuses an unsupported method and resolves failure domains', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('notfound.example');
    vi.advanceTimersByTime(600);
    expect(backend.getSnapshot().signIn.step).toBe('notfound');
    backend.actions.submitAddress('untrusted.example');
    vi.advanceTimersByTime(600);
    expect(backend.getSnapshot().signIn.step).toBe('tls');
    backend.actions.submitAddress('example.com');
    vi.advanceTimersByTime(600);
    backend.actions.chooseSignInMethod('windows');
    expect(backend.getSnapshot().signIn.step).toBe('methods');
  });
});

describe('MockBackend scenarios', () => {
  it('builds every listed scenario and labels it', () => {
    const backend = new MockBackend('ready');
    for (const scenario of SCENARIOS) {
      backend.dev.applyScenario(scenario.id);
      expect(SCENARIO_KEYS[scenario.id]).toBeDefined();
    }
  });

  it('labels every sign-in step and can jump to each', () => {
    const backend = new MockBackend('ready');
    for (const step of backend.dev.signInSteps) {
      backend.dev.jumpToSignInStep(step);
      expect(backend.getSnapshot().signIn.step).toBe(step);
      expect(SIGN_IN_STEP_KEYS[step]).toBeDefined();
    }
    expect(backend.dev.signInSteps).toHaveLength(15);
  });

  it('produces live diagnostics only while a call is active, and flags poor quality', () => {
    const backend = new MockBackend('ready');
    expect(backend.getSnapshot().diagnostics.call).toBeNull();
    backend.dev.applyScenario('diag-poor');
    const stats = backend.getSnapshot().diagnostics.call;
    expect(stats?.quality).toBe('poor');
    expect(stats?.lossPercent ?? 0).toBeGreaterThan(3);
    expect(backend.getSnapshot().diagnostics.lossSeries.length).toBe(60);
  });

  it('is deterministic for the same scenario', () => {
    const left = new MockBackend('diag-good').getSnapshot().diagnostics;
    const right = new MockBackend('diag-good').getSnapshot().diagnostics;
    expect(left).toEqual(right);
  });
});

describe('Tauri contract', () => {
  it('exposes every mock action so the real backend never silently lacks one', () => {
    const mockActions = Object.keys(new MockBackend('ready').actions).sort();
    const tauriActions = [...TAURI_ACTION_NAMES, 'dismissError'].sort();
    expect(tauriActions).toEqual(mockActions);
  });

  it('parses core events and statuses and rejects malformed payloads', () => {
    expect(parseCoreEvent({ kind: 'started' })).toEqual({ kind: 'started' });
    expect(parseCoreEvent({ kind: 'settings_changed', key: 'language' })).toEqual({
      kind: 'settings_changed',
      key: 'language',
    });
    expect(parseCoreEvent({ kind: 'events_skipped', count: 3 })).toEqual({
      kind: 'events_skipped',
      count: 3,
    });
    expect(parseCoreEvent({ kind: 'events_skipped' })).toBeNull();
    expect(parseCoreEvent('started')).toBeNull();
    expect(parseCoreStatus({ status: 'running', dataDirReady: true })).toEqual({
      status: 'running',
      dataDirReady: true,
    });
    expect(parseCoreStatus({ status: 'weird', dataDirReady: true })).toBeNull();
  });
});

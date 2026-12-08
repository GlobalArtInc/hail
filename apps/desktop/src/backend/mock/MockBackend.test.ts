import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SIGN_IN_STEP_KEYS, SCENARIO_KEYS } from '../../screens/devtools/labels';
import { partyFromContact } from '../party';
import { CONTACTS, MARCUS, PERSONAL_ID, PRIYA, SALES_LINE_ID } from './fixtures';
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

  it('signals remote ringing while an outgoing call rings and nothing once it connects', () => {
    const backend = new MockBackend('ready');
    backend.actions.placeCall(SALES_LINE_ID, MARCUS);
    expect(backend.getSnapshot().calls[0]?.signalling).toBe('ringing');
    vi.advanceTimersByTime(1500);
    expect(backend.getSnapshot().calls[0]?.signalling).toBeNull();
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
    expect(backend.getSnapshot().transfer).toBeNull();
  });

  it('dissolves the transfer when either of its calls hangs up', () => {
    const backend = new MockBackend('call');
    const original = backend.getSnapshot().calls[0]?.id ?? '';
    backend.actions.transferTalkFirst(original, partyFromContact(contactByName('Priya Nair')));
    const consult = backend.getSnapshot().transfer?.consultCallId ?? '';
    backend.actions.hangUp(original);
    let snapshot = backend.getSnapshot();
    expect(snapshot.transfer).toBeNull();
    expect(snapshot.calls.map((call) => call.id)).toEqual([consult]);
    expect(snapshot.calls[0]?.phase).toBe('talking');
    expect(snapshot.focusedCallId).toBe(consult);

    const second = new MockBackend('call');
    const first = second.getSnapshot().calls[0]?.id ?? '';
    second.actions.transferTalkFirst(first, partyFromContact(contactByName('Priya Nair')));
    second.actions.hangUp(second.getSnapshot().transfer?.consultCallId ?? '');
    snapshot = second.getSnapshot();
    expect(snapshot.transfer).toBeNull();
    expect(snapshot.calls.map((call) => call.phase)).toEqual(['talking']);
    expect(snapshot.focusedCallId).toBe(first);
  });
});

describe('MockBackend sign-in', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('walks address, methods, browser and provisioning to a signed-in session', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('ana.ribeiro@example.com');
    expect(backend.getSnapshot().signIn.step).toBe('resolving');
    vi.advanceTimersByTime(600);
    expect(backend.getSnapshot().signIn.step).toBe('methods');
    backend.actions.chooseSignInMethod('hail');
    expect(backend.getSnapshot().signIn.step).toBe('browser');
    vi.advanceTimersByTime(1500);
    expect(backend.getSnapshot().signIn.step).toBe('provisioning');
    vi.advanceTimersByTime(3000);
    expect(backend.getSnapshot().session).toBe('signed-in');
    expect(backend.getSnapshot().accounts.length).toBeGreaterThan(0);
  });

  it('starts a single method at once and sends back to the address', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('ana@single.example');
    vi.advanceTimersByTime(600);
    expect(backend.getSnapshot().signIn.step).toBe('browser');
    backend.actions.signInBack();
    expect(backend.getSnapshot().signIn.step).toBe('address');
    vi.advanceTimersByTime(3000);
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
  });

  it('opens the password form for a single method that cannot use a browser', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('ana@nobrowser.example');
    vi.advanceTimersByTime(600);
    expect(backend.getSnapshot().signIn.step).toBe('challenge');
    backend.actions.signInBack();
    expect(backend.getSnapshot().signIn.step).toBe('address');
  });

  it('returns from a chosen browser method to the methods', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('example.com');
    vi.advanceTimersByTime(600);
    backend.actions.chooseSignInMethod('sso');
    backend.actions.signInBack();
    expect(backend.getSnapshot().signIn.step).toBe('methods');
  });

  it('reports a wrong password and a locked account without signing in', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('nobrowser.example');
    vi.advanceTimersByTime(600);
    backend.actions.submitChallenge({ password: 'wrong' });
    expect(backend.getSnapshot().signIn.step).toBe('challenge-error');
    backend.actions.submitChallenge({ password: 'locked' });
    expect(backend.getSnapshot().signIn.step).toBe('locked');
    expect(backend.getSnapshot().session).toBe('needs-sign-in');
  });

  it('applies only the address lookup that is still current', () => {
    const backend = new MockBackend('first-run');
    backend.actions.submitAddress('a@first.example');
    vi.advanceTimersByTime(300);
    backend.actions.signInRestart();
    backend.actions.submitAddress('b@second.example');
    vi.advanceTimersByTime(300);
    expect(backend.getSnapshot().signIn.step).toBe('resolving');
    expect(backend.getSnapshot().signIn.address).toBe('b@second.example');
    vi.advanceTimersByTime(300);
    expect(backend.getSnapshot().signIn.step).toBe('methods');
    expect(backend.getSnapshot().signIn.address).toBe('b@second.example');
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

  it.each([
    ['call-calling', 'calling'],
    ['call-ringing', 'ringing'],
    ['call-early-media', 'early-media'],
    ['call', null],
    ['incoming', null],
  ])('puts the %s scenario on the stage %s', (scenario, signalling) => {
    const call = new MockBackend(scenario).getSnapshot().calls[0];
    expect(call?.signalling ?? null).toBe(signalling);
    expect(call?.direction ?? 'outgoing').toBe('outgoing');
  });

  it('refuses adding and editing a personal account in the view only scenario', () => {
    const backend = new MockBackend('personal-view-only');
    const before = backend.getSnapshot().accounts;
    const draft = {
      label: null,
      displayName: null,
      username: 'lab',
      authUser: null,
      domain: 'sip.example.net',
      port: null,
      transport: 'tls',
      encryption: 'required',
      password: 'pw',
    } as const;
    backend.actions.addPersonalAccount(draft);
    expect(backend.getSnapshot().error?.code).toBe('personal-accounts-off');
    backend.actions.updatePersonalAccount(PERSONAL_ID, draft);
    expect(backend.getSnapshot().accounts).toEqual(before);
    backend.actions.removeAccount(PERSONAL_ID);
    expect(backend.getSnapshot().accounts.some((entry) => entry.id === PERSONAL_ID)).toBe(false);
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

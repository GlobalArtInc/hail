import { describe, expect, it } from 'vitest';
import { emptySnapshot } from '../snapshot';
import type { AppSnapshot } from '../types';
import type { WireCall } from './callContract';
import { CallMirror } from './callState';
import type { WireCallStats, WireState } from './contract';

const START = 1_767_268_800_000;

function wireCall(id: string, overrides: Partial<WireCall> = {}): WireCall {
  return {
    id,
    line: Number(id),
    accountId: 'line-1',
    direction: 'outgoing',
    peer: `sip:20${id}@pbx.example.org`,
    displayName: null,
    phase: 'established',
    media: 'live',
    remoteHold: false,
    muted: false,
    ending: false,
    startedAtMs: START,
    answeredAtMs: START + 5_000,
    transfer: { kind: 'none', stage: null, consultId: null },
    consultFor: null,
    transferRequest: null,
    ...overrides,
  };
}

function state(
  calls: readonly WireCall[],
  stats: Readonly<Record<string, WireCallStats>> = {},
): WireState {
  return {
    calls,
    diagnostics: { trace: { on: false, expiresAtMs: null }, stats },
  } as WireState;
}

function rated(estimatedMos: number): WireCallStats {
  return {
    codec: null,
    packetsSent: null,
    packetsReceived: null,
    packetsLost: null,
    lossPercent: null,
    jitterMs: null,
    roundTripMs: null,
    estimatedMos,
    mediaPath: null,
    signalling: null,
    mediaEncryption: null,
    localAddress: null,
    remoteAddress: null,
  };
}

function base(): AppSnapshot {
  return {
    ...emptySnapshot(),
    accounts: [
      {
        id: 'line-1',
        label: 'Office',
        address: 'sip:alice@pbx.example.org',
        authUser: null,
        kind: 'provisioned',
        status: 'registered',
        registrationFailure: null,
        serverLabel: 'pbx.example.org',
        transport: 'tls',
        encryption: 'required',
        registeredSinceMs: null,
        ringEnabled: true,
        extension: null,
        proxy: null,
        manual: null,
      },
    ],
  };
}

function viewed(mirror: CallMirror, snapshot: AppSnapshot, calls: readonly WireCall[], at: number) {
  return { ...snapshot, ...mirror.view(snapshot, state(calls), at) };
}

describe('call state mapping', () => {
  it('maps phases, mute, the consultation and the times of every call', () => {
    const mirror = new CallMirror();
    const calls = [
      wireCall('4', {
        media: 'held',
        muted: true,
        transfer: { kind: 'consulting', stage: null, consultId: '5' },
      }),
      wireCall('5', { phase: 'ringing', answeredAtMs: null, consultFor: '4', displayName: 'Desk' }),
    ];
    const first = viewed(mirror, base(), calls, START + 65_000);
    expect(first.calls.map((call) => [call.id, call.phase, call.muted])).toEqual([
      ['4', 'consult-waiting', true],
      ['5', 'ringing', false],
    ]);
    expect(first.calls[0]?.elapsedSeconds).toBe(60);
    expect(first.calls[1]?.party).toEqual({
      name: 'Desk',
      number: 'sip:205@pbx.example.org',
      extension: null,
    });
    expect(first.calls[0]?.encrypted).toBe(true);
    expect(first.transfer).toEqual({ originalCallId: '4', consultCallId: '5' });
    expect(first.focusedCallId).toBe('5');
    const later = viewed(mirror, first, calls, START + 75_000);
    expect(later.calls[0]?.heldSeconds).toBe(10);
    expect(later.focusedCallId).toBe('5');
  });

  it('lists a ringing call as incoming only and keeps it out of the calls', () => {
    const mirror = new CallMirror();
    const view = viewed(
      mirror,
      base(),
      [
        wireCall('1'),
        wireCall('2', { direction: 'incoming', phase: 'incoming', displayName: 'Ana' }),
        wireCall('3', { direction: 'incoming', phase: 'incoming', ending: true }),
      ],
      START,
    );
    expect(view.calls.map((call) => call.id)).toEqual(['1']);
    expect(view.incoming).toEqual([
      {
        id: '2',
        party: { name: 'Ana', number: 'sip:202@pbx.example.org', extension: null },
        accountId: 'line-1',
        accountLabel: 'Office',
        waiting: true,
      },
    ]);
  });

  it('moves the focus to a new call and back to the live call when it ends', () => {
    const mirror = new CallMirror();
    const one = viewed(mirror, base(), [wireCall('1')], START);
    expect(one.focusedCallId).toBe('1');
    const two = viewed(
      mirror,
      one,
      [wireCall('1', { media: 'hold_pending' }), wireCall('2')],
      START,
    );
    expect(two.focusedCallId).toBe('2');
    expect(two.calls[0]?.phase).toBe('held');
    const back = viewed(
      mirror,
      { ...two, focusedCallId: '1' },
      [wireCall('1', { media: 'held' }), wireCall('2')],
      START,
    );
    expect(back.focusedCallId).toBe('1');
    const alone = viewed(mirror, two, [wireCall('1', { media: 'resume_pending' })], START);
    expect(alone.focusedCallId).toBe('1');
    expect(alone.calls[0]?.phase).toBe('talking');
    expect(viewed(mirror, alone, [], START).focusedCallId).toBeNull();
  });

  it('rates the quality from the reported MOS and leaves it empty without one', () => {
    const calls = ['1', '2', '3', '4'].map((id) => wireCall(id));
    const stats = { '1': rated(4.0), '2': rated(3.6), '3': rated(3.59) };
    const view = new CallMirror().view(base(), state(calls, stats), START);
    expect(view.calls.map((call) => call.quality)).toEqual(['good', 'fair', 'poor', null]);
  });

  it('treats an attended transfer as a consultation and lists the calls by line', () => {
    const view = viewed(
      new CallMirror(),
      base(),
      [
        wireCall('5', { consultFor: '4' }),
        wireCall('4', {
          media: 'held',
          transfer: { kind: 'attended', stage: null, consultId: '5' },
        }),
      ],
      START,
    );
    expect(view.calls.map((call) => [call.id, call.phase])).toEqual([
      ['4', 'consult-waiting'],
      ['5', 'talking'],
    ]);
    expect(view.transfer).toEqual({ originalCallId: '4', consultCallId: '5' });
  });

  it('keeps the sent digits per call and forgets them with the call', () => {
    const mirror = new CallMirror();
    mirror.echo('1', '12');
    mirror.echo('1', '#');
    const view = viewed(mirror, base(), [wireCall('1')], START);
    expect(view.calls[0]?.dtmfSent).toBe('12#');
    viewed(mirror, view, [], START);
    expect(viewed(mirror, base(), [wireCall('1')], START).calls[0]?.dtmfSent).toBe('');
  });

  it('carries the line, the pending hold, the far hold, the ending flag and the transfer state', () => {
    const view = viewed(
      new CallMirror(),
      base(),
      [
        wireCall('1', { line: 1, media: 'hold_pending', remoteHold: true, ending: true }),
        wireCall('2', {
          line: 0,
          media: 'resume_pending',
          transfer: { kind: 'blind', stage: 'trying', consultId: null },
          transferRequest: { id: '9', target: 'sip:204@pbx.example.org' },
        }),
        wireCall('3', { line: 2 }),
      ],
      START,
    );
    expect(view.calls.map((call) => call.id)).toEqual(['2', '1', '3']);
    const [resuming, holding, plain] = view.calls;
    expect(resuming).toMatchObject({
      line: 0,
      holdPending: true,
      transfer: { kind: 'blind', stage: 'trying' },
      transferRequest: { id: '9', target: 'sip:204@pbx.example.org' },
    });
    expect(holding).toMatchObject({ line: 1, holdPending: true, remoteHold: true, ending: true });
    expect(plain).toMatchObject({
      holdPending: false,
      remoteHold: false,
      ending: false,
      transfer: { kind: 'none', stage: null },
      transferRequest: null,
    });
  });

  it('counts a call that is still being set up from nothing', () => {
    const view = viewed(
      new CallMirror(),
      base(),
      [wireCall('1', { phase: 'calling', answeredAtMs: null })],
      START + 90_000,
    );
    expect(view.calls[0]).toMatchObject({ phase: 'ringing', elapsedSeconds: 0 });
  });

  it.each([
    ['calling', 'calling'],
    ['ringing', 'ringing'],
    ['early_media', 'early-media'],
    ['established', null],
  ] as const)('maps the outgoing wire stage %s to the signalling %s', (stage, expected) => {
    const view = viewed(
      new CallMirror(),
      base(),
      [wireCall('1', { phase: stage, answeredAtMs: stage === 'established' ? START : null })],
      START,
    );
    expect(view.calls[0]?.signalling).toBe(expected);
  });

  it('has no signalling stage for an incoming call that is being answered', () => {
    const view = viewed(
      new CallMirror(),
      base(),
      [
        wireCall('1', { direction: 'incoming', phase: 'answering', answeredAtMs: null }),
        wireCall('2', { direction: 'incoming', phase: 'ringing', answeredAtMs: null }),
      ],
      START,
    );
    expect(view.calls.map((call) => call.signalling)).toEqual([null, null]);
  });
});

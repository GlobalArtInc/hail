import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { parseIncomingMessage, parseStreamMessage } from './wire';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');

type Json = Record<string, unknown>;

function callsSlice(): Json {
  return JSON.parse(readFileSync(join(FIXTURES, 'slice-calls.json'), 'utf8')) as Json;
}

function firstCall(slice: Json): Json {
  return (slice.value as Json[])[0]!;
}

function withFirstCall(edit: (call: Json) => void): Json {
  const slice = callsSlice();
  edit(firstCall(slice));
  return slice;
}

const INCOMING = {
  type: 'incoming',
  rev: 7,
  calls: [{ callId: '12', name: 'Ana', number: '201', accountLabel: 'Office', waiting: true }],
};

describe('calls part of the state', () => {
  it('reads every field of the client fixture', () => {
    const parsed = parseStreamMessage(callsSlice());
    expect(parsed?.type === 'slice' && parsed.patch.calls).toEqual([
      {
        id: '4',
        line: 0,
        accountId: 'line-1',
        direction: 'outgoing',
        peer: 'sip:201@pbx.example.org',
        displayName: null,
        phase: 'established',
        media: 'held',
        remoteHold: false,
        muted: true,
        ending: false,
        startedAtMs: 1767268800000,
        answeredAtMs: 1767268805000,
        transfer: { kind: 'consulting', stage: null, consultId: '5' },
        consultFor: null,
        transferRequest: { id: '2', target: 'sip:204@pbx.example.org' },
      },
      expect.objectContaining({ id: '5', phase: 'ringing', consultFor: '4', line: 1 }),
    ]);
  });

  it.each(['incoming', 'answering', 'calling', 'ringing', 'early_media', 'established'])(
    'reads the stage %s',
    (stage) => {
      const parsed = parseStreamMessage(
        withFirstCall((call) => {
          call.phase = stage;
        }),
      );
      expect(parsed?.type === 'slice' && parsed.patch.calls?.[0]?.phase).toBe(stage);
    },
  );

  it('ignores fields it does not know', () => {
    const parsed = parseStreamMessage(
      withFirstCall((call) => {
        call.quality = 'excellent';
        (call.transfer as Json).note = 'x';
      }),
    );
    expect(parsed?.type === 'slice' && parsed.patch.calls?.[0]?.id).toBe('4');
  });

  it.each([
    ['a missing mute flag', (call: Json) => delete call.muted],
    ['a missing start time', (call: Json) => delete call.startedAtMs],
    ['a missing transfer', (call: Json) => delete call.transfer],
    ['a missing transfer kind', (call: Json) => delete (call.transfer as Json).kind],
    ['an unknown phase', (call: Json) => (call.phase = 'parked')],
    ['an unknown media state', (call: Json) => (call.media = 'muted')],
    ['an unknown transfer stage', (call: Json) => ((call.transfer as Json).stage = 'failed')],
    ['a call id that is not decimal', (call: Json) => (call.id = 'c4')],
    ['a call id that is too long', (call: Json) => (call.id = '1'.repeat(21))],
    ['a consult id that is not decimal', (call: Json) => (call.consultFor = 'x')],
    [
      'a transfer request without a target',
      (call: Json) => delete (call.transferRequest as Json).target,
    ],
    ['a negative line', (call: Json) => (call.line = -1)],
    ['a missing answer time', (call: Json) => delete call.answeredAtMs],
  ])('rejects %s', (_case, edit) => {
    expect(parseStreamMessage(withFirstCall(edit))).toBeNull();
  });

  it('rejects a calls part that is not a list', () => {
    expect(parseStreamMessage({ ...callsSlice(), value: {} })).toBeNull();
  });
});

describe('incoming channel message', () => {
  it('reads the minimal call list the bridge sends', () => {
    expect(parseIncomingMessage(INCOMING)).toEqual(INCOMING);
    expect(parseIncomingMessage({ ...INCOMING, calls: [] })).toEqual({ ...INCOMING, calls: [] });
  });

  it('ignores unknown fields and rejects missing or malformed ones', () => {
    const [call] = INCOMING.calls;
    expect(parseIncomingMessage({ ...INCOMING, calls: [{ ...call, extra: 1 }] })?.calls).toEqual(
      INCOMING.calls,
    );
    for (const broken of [
      { ...call, callId: 'x' },
      { ...call, waiting: 'yes' },
      { callId: '12', number: '201', accountLabel: 'Office', waiting: false },
    ]) {
      expect(parseIncomingMessage({ ...INCOMING, calls: [broken] })).toBeNull();
    }
    expect(parseIncomingMessage({ ...INCOMING, type: 'snapshot' })).toBeNull();
  });
});

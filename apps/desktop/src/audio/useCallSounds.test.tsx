import { act, render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { MARCUS, SALES_LINE_ID, baseSnapshot, makeCall } from '../backend/mock/fixtures';
import { BackendProvider } from '../backend/react';
import type { Call, CallSignalling } from '../backend/types';
import { CallSounds } from '../shell/CallSounds';
import { FakeBackend } from '../test/fakeBackend';
import { FakeToneOutput } from '../test/fakeTones';
import { DEFAULT_SOUND_PREFERENCES, setSoundPreferences } from './preferences';
import { ToneOutputProvider } from './react';

function outgoing(signalling: CallSignalling | null, overrides: Partial<Call> = {}): Call {
  return makeCall('call-1', MARCUS, SALES_LINE_ID, {
    phase: signalling === null ? 'talking' : 'ringing',
    signalling,
    ...overrides,
  });
}

function mount(calls: readonly Call[]) {
  const backend = new FakeBackend({ ...baseSnapshot(), calls });
  const tones = new FakeToneOutput();
  const view = render(
    <ToneOutputProvider output={tones}>
      <BackendProvider backend={backend}>
        <CallSounds />
      </BackendProvider>
    </ToneOutputProvider>,
  );
  return { backend, tones, view };
}

describe('ringback of an outgoing call', () => {
  it('starts when the far end is ringing', () => {
    const { tones } = mount([outgoing('ringing')]);
    expect(tones.frequencies).toEqual([[425]]);
    expect(tones.sounding).toHaveLength(1);
  });

  it.each(['calling', 'early-media'] as const)('stays silent while the stage is %s', (stage) => {
    const { tones } = mount([outgoing(stage)]);
    expect(tones.voices).toHaveLength(0);
  });

  it('stays silent for an incoming call', () => {
    const { tones } = mount([outgoing('ringing', { direction: 'incoming' })]);
    expect(tones.voices).toHaveLength(0);
  });

  it('stays silent for a call being ended and for a call with no setup stage', () => {
    expect(mount([outgoing('ringing', { ending: true })]).tones.voices).toHaveLength(0);
    expect(mount([outgoing(null, { phase: 'ringing' })]).tones.voices).toHaveLength(0);
  });

  it.each([
    ['the PBX starts its own tone', [outgoing('early-media')]],
    ['the call is answered', [outgoing(null)]],
    ['the call is gone', []],
    ['the call is being ended', [outgoing('ringing', { ending: true })]],
  ])('stops when %s', (_case, calls) => {
    const { backend, tones } = mount([outgoing('ringing')]);
    backend.show({ calls });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(0);
  });

  it('is not started again by a snapshot that changes nothing for it', () => {
    const { backend, tones } = mount([outgoing('ringing')]);
    backend.show({ calls: [outgoing('ringing')] });
    backend.show({ calls: [outgoing('ringing', { elapsedSeconds: 3 })], nowMs: 9 });
    backend.show({ voicemailCount: 7 });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(1);
  });

  it('starts once more when the call rings again after a pause', () => {
    const { backend, tones } = mount([outgoing('ringing')]);
    backend.show({ calls: [outgoing('early-media')] });
    backend.show({ calls: [outgoing('ringing')] });
    expect(tones.voices).toHaveLength(2);
    expect(tones.sounding).toHaveLength(1);
  });

  it('does not play over a call that is being talked on, but does over a held one', () => {
    const talkingOne = makeCall('call-9', MARCUS, SALES_LINE_ID, { phase: 'talking' });
    expect(mount([talkingOne, outgoing('ringing', { id: 'call-2' })]).tones.voices).toHaveLength(0);
    const held = makeCall('call-9', MARCUS, SALES_LINE_ID, { phase: 'held' });
    expect(mount([held, outgoing('ringing', { id: 'call-2' })]).tones.voices).toHaveLength(1);
  });

  it('does not play over the PBX tone of another line', () => {
    const { tones } = mount([outgoing('ringing'), outgoing('early-media', { id: 'call-2' })]);
    expect(tones.voices).toHaveLength(0);
  });

  it('stops when the window goes away', () => {
    const { tones, view } = mount([outgoing('ringing')]);
    view.unmount();
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(0);
  });

  it('is silent when the setting is off, and follows the setting live', () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringback: false });
    const { tones } = mount([outgoing('ringing')]);
    expect(tones.voices).toHaveLength(0);
    act(() => {
      setSoundPreferences(DEFAULT_SOUND_PREFERENCES);
    });
    expect(tones.sounding).toHaveLength(1);
    act(() => {
      setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringback: false });
    });
    expect(tones.sounding).toHaveLength(0);
  });

  it('uses the chosen region', () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, region: 'us' });
    const { tones } = mount([outgoing('ringing')]);
    expect(tones.frequencies).toEqual([[440, 480]]);
    expect(tones.requests[0]?.schedule).toEqual({ onMs: 2000, offMs: 4000, repeat: true });
  });

  it('wakes the audio output on the first user gesture', () => {
    const { tones } = mount([]);
    expect(tones.prepared).toBe(0);
    act(() => {
      window.dispatchEvent(new Event('pointerdown'));
    });
    expect(tones.prepared).toBe(1);
  });

  it('wakes the audio output on the first key press too', () => {
    const { tones } = mount([]);
    act(() => {
      window.dispatchEvent(new Event('keydown'));
    });
    expect(tones.prepared).toBe(1);
  });
});

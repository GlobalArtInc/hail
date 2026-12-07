import { act } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { HELENA } from '../backend/mock/fixtures';
import type { IncomingCall } from '../backend/types';
import { openToned } from '../test/fakeTones';
import { other, ringing, snapshotWith, talking } from '../test/callHarness';
import { DEFAULT_SOUND_PREFERENCES, setSoundPreferences } from './preferences';

const FIRST = ringing('7');
const SECOND = ringing('8', { party: HELENA });
const WAITING = { ...ringing('9'), waiting: true };

function windowWith(incoming: readonly IncomingCall[], rest = {}) {
  return openToned(snapshotWith([], { incoming, ...rest }), '#/incoming');
}

describe('incoming melody', () => {
  it('starts when a ringing call appears and plays the double ring', () => {
    const { backend, tones } = windowWith([]);
    expect(tones.voices).toHaveLength(0);
    backend.show({ incoming: [FIRST] });
    expect(tones.frequencies).toEqual([[523, 659]]);
    expect(tones.sounding).toHaveLength(1);
  });

  it('plays for a call already listed when the window opens', () => {
    expect(windowWith([FIRST]).tones.sounding).toHaveLength(1);
  });

  it('is silent when the setting is off, and a change applies to the next call', () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringtone: false });
    const { backend, tones } = windowWith([FIRST]);
    expect(tones.voices).toHaveLength(0);
    backend.show({ incoming: [WAITING] });
    expect(tones.voices).toHaveLength(0);
    act(() => {
      setSoundPreferences(DEFAULT_SOUND_PREFERENCES);
    });
    expect(tones.sounding).toHaveLength(1);
  });

  it('is silent while do not disturb is on', () => {
    const { backend, tones } = windowWith([FIRST], {
      settings: { personalAccountsAllowed: true, doNotDisturb: true },
    });
    expect(tones.voices).toHaveLength(0);
    backend.show({ incoming: [FIRST, SECOND] });
    expect(tones.voices).toHaveLength(0);
  });

  it('stops when the only call is answered, declined or cancelled', () => {
    const { backend, tones } = windowWith([FIRST]);
    backend.show({ incoming: [] });
    expect(tones.voices).toHaveLength(1);
    expect(tones.voices[0]?.stopped).toBe(true);
    expect(tones.sounding).toHaveLength(0);
  });

  it('goes on without a gap when one of two calls leaves', () => {
    const { backend, tones } = windowWith([FIRST, SECOND]);
    backend.show({ incoming: [SECOND] });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(1);
  });

  it('stops when the window goes away', () => {
    const { tones, view } = windowWith([FIRST]);
    view.unmount();
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(0);
  });

  it('is not started again by a snapshot that changes nothing for it', () => {
    const { backend, tones } = windowWith([FIRST]);
    backend.show({ incoming: [{ ...FIRST }] });
    backend.show({ voicemailCount: 3 });
    backend.show({ nowMs: 99 });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(1);
  });

  it('plays one melody for several calls in a row', () => {
    const { backend, tones } = windowWith([FIRST]);
    backend.show({ incoming: [FIRST, SECOND] });
    backend.show({ incoming: [FIRST, SECOND, ringing('10')] });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(1);
  });

  it('starts again for the next call after the first one ended', () => {
    const { backend, tones } = windowWith([FIRST]);
    backend.show({ incoming: [] });
    backend.show({ incoming: [SECOND] });
    expect(tones.voices).toHaveLength(2);
    expect(tones.sounding).toHaveLength(1);
  });
});

describe('call waiting beep', () => {
  it('plays instead of the melody when the core says another call exists', () => {
    const { tones } = windowWith([WAITING]);
    expect(tones.frequencies).toEqual([[440]]);
    expect(tones.sounding).toHaveLength(1);
  });

  it.each([
    ['talking', talking('4')],
    ['held', talking('4', { phase: 'held' })],
  ])('plays instead of the melody over a call that is %s', (_case, call) => {
    const { tones } = openToned(snapshotWith([call], { incoming: [FIRST] }), '#/incoming');
    expect(tones.frequencies).toEqual([[440]]);
  });

  it('keeps the melody while another call is only ringing or dialling', () => {
    const dialling = other('5', { phase: 'ringing', signalling: 'calling' });
    const { tones } = openToned(snapshotWith([dialling], { incoming: [FIRST] }), '#/incoming');
    expect(tones.frequencies).toEqual([[523, 659]]);
  });

  it('keeps the melody for the first of two ringing calls and switches when it is answered', () => {
    const { backend, tones } = windowWith([FIRST, WAITING]);
    expect(tones.frequencies).toEqual([[523, 659]]);
    backend.show({ incoming: [WAITING] });
    expect(tones.voices[0]?.stopped).toBe(true);
    expect(tones.frequencies).toEqual([[523, 659], [440]]);
    expect(tones.sounding).toHaveLength(1);
  });

  it('is silent when the ringtone setting is off or do not disturb is on', () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringtone: false });
    expect(windowWith([WAITING]).tones.voices).toHaveLength(0);
    setSoundPreferences(DEFAULT_SOUND_PREFERENCES);
    const dnd = { settings: { personalAccountsAllowed: true, doNotDisturb: true } };
    expect(windowWith([WAITING], dnd).tones.voices).toHaveLength(0);
  });
});

describe('main window', () => {
  it('plays no melody for a call, with or without the incoming list filled', () => {
    const { backend, tones } = openToned(snapshotWith([], { incoming: [FIRST] }), '#/keypad');
    backend.show({ incoming: [FIRST, SECOND] });
    expect(tones.voices).toHaveLength(0);
  });
});

import { act } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { HELENA } from '../backend/mock/fixtures';
import type { IncomingCall } from '../backend/types';
import { openToned } from '../test/fakeTones';
import { ringing, snapshotWith } from '../test/callHarness';
import { DEFAULT_SOUND_PREFERENCES, SOUND_STORAGE_KEY, setSoundPreferences } from './preferences';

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

  it('follows the setting at once, turning it off and on while a call rings', () => {
    const { backend, tones } = windowWith([FIRST]);
    expect(tones.sounding).toHaveLength(1);
    act(() => {
      setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringtone: false });
    });
    expect(tones.sounding).toHaveLength(0);
    backend.show({ incoming: [FIRST, SECOND] });
    expect(tones.voices).toHaveLength(1);
    act(() => {
      setSoundPreferences(DEFAULT_SOUND_PREFERENCES);
    });
    expect(tones.voices).toHaveLength(2);
    expect(tones.sounding).toHaveLength(1);
  });

  it('stops when another window turns the setting off', () => {
    const { tones } = windowWith([FIRST]);
    act(() => {
      window.localStorage.setItem(
        SOUND_STORAGE_KEY,
        JSON.stringify({ ...DEFAULT_SOUND_PREFERENCES, ringtone: false }),
      );
      window.dispatchEvent(new StorageEvent('storage', { key: SOUND_STORAGE_KEY }));
    });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(0);
  });

  it('stays silent from the start when the setting is off', () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringtone: false });
    const { backend, tones } = windowWith([FIRST]);
    backend.show({ incoming: [FIRST, WAITING] });
    expect(tones.voices).toHaveLength(0);
  });

  it('is silent while do not disturb is on', () => {
    const { backend, tones } = windowWith([FIRST], {
      settings: {
        personalAccountsAllowed: true,
        personalAccountsViewOnly: false,
        doNotDisturb: true,
      },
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

describe('incoming melody while the core marks calls as waiting', () => {
  it('plays the melody for one call marked waiting', () => {
    const { tones } = windowWith([WAITING]);
    expect(tones.frequencies).toEqual([[523, 659]]);
    expect(tones.sounding).toHaveLength(1);
  });

  it('plays one melody for two calls that are both marked waiting', () => {
    const { backend, tones } = windowWith([WAITING, { ...WAITING, id: '10' }]);
    expect(tones.frequencies).toEqual([[523, 659]]);
    backend.show({ incoming: [{ ...WAITING, id: '10' }] });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(1);
  });

  it('does not change the sound when a call becomes waiting or stops being waiting', () => {
    const { backend, tones } = windowWith([FIRST]);
    backend.show({ incoming: [{ ...FIRST, waiting: true }] });
    backend.show({ incoming: [FIRST] });
    expect(tones.voices).toHaveLength(1);
    expect(tones.sounding).toHaveLength(1);
  });

  it('is silent when the setting is off or do not disturb is on, whatever the calls say', () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, ringtone: false });
    expect(windowWith([WAITING]).tones.voices).toHaveLength(0);
    setSoundPreferences(DEFAULT_SOUND_PREFERENCES);
    const dnd = {
      settings: {
        personalAccountsAllowed: true,
        personalAccountsViewOnly: false,
        doNotDisturb: true,
      },
    };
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

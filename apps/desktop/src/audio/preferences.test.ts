import { describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_SOUND_PREFERENCES,
  SOUND_STORAGE_KEY,
  getSoundPreferences,
  setSoundPreferences,
  subscribeSoundPreferences,
} from './preferences';

describe('sound preferences', () => {
  it('start with every sound on and the European ringback', () => {
    expect(getSoundPreferences()).toEqual({
      keyTones: true,
      ringback: true,
      ringtone: true,
      region: 'europe',
    });
  });

  it('are saved, read back and announced to listeners', () => {
    const listener = vi.fn();
    const unsubscribe = subscribeSoundPreferences(listener);
    const next = { keyTones: false, ringback: true, ringtone: false, region: 'us' as const };
    expect(setSoundPreferences(next)).toBe(true);
    expect(getSoundPreferences()).toEqual(next);
    expect(getSoundPreferences()).toBe(getSoundPreferences());
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
    setSoundPreferences(DEFAULT_SOUND_PREFERENCES);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['not json', 'nope'],
    ['not an object', '3'],
    ['null', 'null'],
  ])('fall back to the defaults when the stored value is %s', (_case, raw) => {
    window.localStorage.setItem(SOUND_STORAGE_KEY, raw);
    expect(getSoundPreferences()).toEqual(DEFAULT_SOUND_PREFERENCES);
  });

  it('keep what is valid and default the rest of a damaged value', () => {
    window.localStorage.setItem(
      SOUND_STORAGE_KEY,
      JSON.stringify({ keyTones: false, ringback: 'yes', ringtone: 0, region: 'mars' }),
    );
    expect(getSoundPreferences()).toEqual({
      keyTones: false,
      ringback: true,
      ringtone: true,
      region: 'europe',
    });
  });

  it('stay in effect for the session when the storage refuses the write', () => {
    const refuse = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('full');
    });
    const next = { keyTones: false, ringback: false, ringtone: false, region: 'us' as const };
    expect(setSoundPreferences(next)).toBe(false);
    expect(getSoundPreferences()).toEqual(next);
    refuse.mockRestore();
    expect(setSoundPreferences(DEFAULT_SOUND_PREFERENCES)).toBe(true);
    expect(getSoundPreferences()).toEqual(DEFAULT_SOUND_PREFERENCES);
  });
});

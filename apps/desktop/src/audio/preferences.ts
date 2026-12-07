import type { RingbackRegion, SoundPreferences } from './types';

export const SOUND_STORAGE_KEY = 'hail-desktop-sounds';

export const RINGBACK_REGIONS: readonly RingbackRegion[] = ['europe', 'us'];

export const DEFAULT_SOUND_PREFERENCES: SoundPreferences = {
  keyTones: true,
  ringback: true,
  ringtone: true,
  region: 'europe',
};

interface Cached {
  readonly raw: string | null;
  readonly value: SoundPreferences;
}

type Listener = () => void;

const listeners = new Set<Listener>();
let cached: Cached = { raw: null, value: DEFAULT_SOUND_PREFERENCES };
let unsaved: SoundPreferences | null = null;

function flag(value: unknown, fallback: boolean): boolean {
  return typeof value === 'boolean' ? value : fallback;
}

function region(value: unknown): RingbackRegion {
  return RINGBACK_REGIONS.find((known) => known === value) ?? DEFAULT_SOUND_PREFERENCES.region;
}

function parse(raw: string | null): SoundPreferences {
  if (raw === null) {
    return DEFAULT_SOUND_PREFERENCES;
  }
  let stored: unknown;
  try {
    stored = JSON.parse(raw);
  } catch {
    return DEFAULT_SOUND_PREFERENCES;
  }
  if (typeof stored !== 'object' || stored === null) {
    return DEFAULT_SOUND_PREFERENCES;
  }
  const fields = stored as Readonly<Record<string, unknown>>;
  return {
    keyTones: flag(fields.keyTones, DEFAULT_SOUND_PREFERENCES.keyTones),
    ringback: flag(fields.ringback, DEFAULT_SOUND_PREFERENCES.ringback),
    ringtone: flag(fields.ringtone, DEFAULT_SOUND_PREFERENCES.ringtone),
    region: region(fields.region),
  };
}

function readRaw(): string | null {
  try {
    return window.localStorage.getItem(SOUND_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function getSoundPreferences(): SoundPreferences {
  if (unsaved !== null) {
    return unsaved;
  }
  const raw = readRaw();
  if (raw !== cached.raw) {
    cached = { raw, value: parse(raw) };
  }
  return cached.value;
}

export function setSoundPreferences(preferences: SoundPreferences): boolean {
  let stored = true;
  try {
    window.localStorage.setItem(SOUND_STORAGE_KEY, JSON.stringify(preferences));
  } catch {
    stored = false;
  }
  unsaved = stored ? null : preferences;
  for (const listener of listeners) {
    listener();
  }
  return stored;
}

export function subscribeSoundPreferences(listener: Listener): () => void {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => {
    if (event.key === SOUND_STORAGE_KEY || event.key === null) {
      listener();
    }
  };
  window.addEventListener('storage', onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener('storage', onStorage);
  };
}

import type { RingbackRegion, ToneBurst, ToneHandle, ToneOutput, ToneRequest } from './types';

export const MAX_TONE_GAIN = 0.2;
export const KEY_TONE_GAIN = 0.15;
export const RINGBACK_GAIN = 0.12;
export const RINGTONE_GAIN = 0.18;
export const WAITING_TONE_GAIN = 0.12;
export const KEY_TONE_MS = 120;
export const TONE_FADE_MS = 10;
export const RINGTONE_FADE_MS = 15;
export const MAX_KEY_TONES = 4;

const DTMF_LOW_HZ: readonly number[] = [697, 770, 852, 941];
const DTMF_HIGH_HZ: readonly number[] = [1209, 1336, 1477, 1633];
const DTMF_GRID: readonly (readonly string[])[] = [
  ['1', '2', '3', 'A'],
  ['4', '5', '6', 'B'],
  ['7', '8', '9', 'C'],
  ['*', '0', '#', 'D'],
];

export const DTMF_SYMBOLS: readonly string[] = DTMF_GRID.flat();

export function dtmfFrequencies(symbol: string): readonly number[] | null {
  if (symbol.length !== 1) {
    return null;
  }
  for (const [row, line] of DTMF_GRID.entries()) {
    const low = DTMF_LOW_HZ[row];
    const high = DTMF_HIGH_HZ[line.indexOf(symbol)];
    if (low !== undefined && high !== undefined) {
      return [low, high];
    }
  }
  return null;
}

export function keyToneRequest(symbol: string, onEnded?: () => void): ToneRequest | null {
  const frequencies = dtmfFrequencies(symbol);
  if (frequencies === null) {
    return null;
  }
  return {
    frequencies,
    gain: KEY_TONE_GAIN,
    fadeMs: TONE_FADE_MS,
    schedule: { onMs: KEY_TONE_MS, offMs: 0, repeat: false },
    onEnded,
  };
}

export function ringbackRequest(region: RingbackRegion): ToneRequest {
  switch (region) {
    case 'europe':
      return {
        frequencies: [425],
        gain: RINGBACK_GAIN,
        fadeMs: TONE_FADE_MS,
        schedule: { onMs: 1000, offMs: 4000, repeat: true },
      };
    case 'us':
      return {
        frequencies: [440, 480],
        gain: RINGBACK_GAIN,
        fadeMs: TONE_FADE_MS,
        schedule: { onMs: 2000, offMs: 4000, repeat: true },
      };
  }
}

export function ringtoneRequest(): ToneRequest {
  return {
    frequencies: [523, 659],
    gain: RINGTONE_GAIN,
    fadeMs: RINGTONE_FADE_MS,
    schedule: {
      onMs: 400,
      offMs: 200,
      repeat: true,
      after: [{ onMs: 400, offMs: 2000 }],
    },
  };
}

export function waitingToneRequest(): ToneRequest {
  return {
    frequencies: [440],
    gain: WAITING_TONE_GAIN,
    fadeMs: TONE_FADE_MS,
    schedule: { onMs: 300, offMs: 7700, repeat: true },
  };
}

export function renderTone(request: ToneRequest, sampleRate: number): Float32Array {
  const { onMs, offMs, after = [] } = request.schedule;
  const bursts: readonly ToneBurst[] = [{ onMs, offMs }, ...after];
  const cycleMs = bursts.reduce((sum, burst) => sum + burst.onMs + burst.offMs, 0);
  const total = Math.max(1, Math.round((sampleRate * cycleMs) / 1000));
  const fade = Math.max(1, Math.round((sampleRate * request.fadeMs) / 1000));
  const peak = Math.min(request.gain, MAX_TONE_GAIN) / Math.max(1, request.frequencies.length);
  const samples = new Float32Array(total);
  let startMs = 0;
  for (const burst of bursts) {
    const first = Math.round((sampleRate * startMs) / 1000);
    const sounding = Math.min(total - first, Math.round((sampleRate * burst.onMs) / 1000));
    for (let index = 0; index < sounding; index += 1) {
      const envelope = Math.min(1, index / fade, (sounding - 1 - index) / fade);
      let sum = 0;
      for (const frequency of request.frequencies) {
        sum += Math.sin((2 * Math.PI * frequency * index) / sampleRate);
      }
      samples[first + index] = peak * envelope * sum;
    }
    startMs += burst.onMs + burst.offMs;
  }
  return samples;
}

export class KeyTonePlayer {
  private readonly active = new Map<number, ToneHandle>();
  private serial = 0;

  constructor(private readonly output: ToneOutput) {}

  play(symbol: string): boolean {
    this.serial += 1;
    const id = this.serial;
    const request = keyToneRequest(symbol, () => {
      this.active.delete(id);
    });
    if (request === null) {
      return false;
    }
    while (this.active.size >= MAX_KEY_TONES) {
      this.evictOldest();
    }
    this.active.set(id, this.output.start(request));
    return true;
  }

  private evictOldest(): void {
    const oldest = this.active.entries().next();
    if (oldest.done === true) {
      return;
    }
    const [id, handle] = oldest.value;
    this.active.delete(id);
    handle.stop();
  }
}

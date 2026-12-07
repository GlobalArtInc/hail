import type { RingbackRegion, ToneHandle, ToneOutput, ToneRequest } from './types';

export const MAX_TONE_GAIN = 0.2;
export const KEY_TONE_GAIN = 0.15;
export const RINGBACK_GAIN = 0.12;
export const KEY_TONE_MS = 120;
export const TONE_FADE_MS = 10;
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

export function renderTone(request: ToneRequest, sampleRate: number): Float32Array {
  const { onMs, offMs } = request.schedule;
  const total = Math.max(1, Math.round((sampleRate * (onMs + offMs)) / 1000));
  const sounding = Math.min(total, Math.round((sampleRate * onMs) / 1000));
  const fade = Math.max(1, Math.round((sampleRate * request.fadeMs) / 1000));
  const peak = Math.min(request.gain, MAX_TONE_GAIN) / Math.max(1, request.frequencies.length);
  const samples = new Float32Array(total);
  for (let index = 0; index < sounding; index += 1) {
    const envelope = Math.min(1, index / fade, (sounding - 1 - index) / fade);
    let sum = 0;
    for (const frequency of request.frequencies) {
      sum += Math.sin((2 * Math.PI * frequency * index) / sampleRate);
    }
    samples[index] = peak * envelope * sum;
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

import { describe, expect, it } from 'vitest';
import { FakeToneOutput } from '../test/fakeTones';
import {
  DTMF_SYMBOLS,
  KEY_TONE_MS,
  KeyTonePlayer,
  MAX_TONE_GAIN,
  dtmfFrequencies,
  keyToneRequest,
  renderTone,
  ringbackRequest,
  ringtoneRequest,
  waitingToneRequest,
} from './tones';

const SAMPLE_RATE = 8000;

const DTMF_TABLE: Readonly<Record<string, readonly [number, number]>> = {
  '1': [697, 1209],
  '2': [697, 1336],
  '3': [697, 1477],
  A: [697, 1633],
  '4': [770, 1209],
  '5': [770, 1336],
  '6': [770, 1477],
  B: [770, 1633],
  '7': [852, 1209],
  '8': [852, 1336],
  '9': [852, 1477],
  C: [852, 1633],
  '*': [941, 1209],
  '0': [941, 1336],
  '#': [941, 1477],
  D: [941, 1633],
};

function peak(samples: Float32Array): number {
  return samples.reduce((largest, sample) => Math.max(largest, Math.abs(sample)), 0);
}

describe('dtmf table', () => {
  it('maps every one of the 16 symbols to its low and high frequency', () => {
    expect(DTMF_SYMBOLS).toHaveLength(16);
    for (const [symbol, pair] of Object.entries(DTMF_TABLE)) {
      expect(dtmfFrequencies(symbol), symbol).toEqual(pair);
    }
  });

  it.each(['', ' ', 'a', 'e', '+', '12', 'Enter'])('has no tone for %j', (symbol) => {
    expect(dtmfFrequencies(symbol)).toBeNull();
    expect(keyToneRequest(symbol)).toBeNull();
  });

  it('asks for a short quiet tone with a fade', () => {
    const request = keyToneRequest('5');
    expect(request?.schedule).toEqual({ onMs: KEY_TONE_MS, offMs: 0, repeat: false });
    expect(request?.gain).toBeLessThanOrEqual(MAX_TONE_GAIN);
    expect(request?.fadeMs).toBe(10);
    expect(KEY_TONE_MS).toBe(120);
  });
});

describe('ringback schedule', () => {
  it('is 425 Hz, one second on and four off, for Europe', () => {
    const request = ringbackRequest('europe');
    expect(request.frequencies).toEqual([425]);
    expect(request.schedule).toEqual({ onMs: 1000, offMs: 4000, repeat: true });
    expect(request.gain).toBeLessThanOrEqual(MAX_TONE_GAIN);
  });

  it('is 440 and 480 Hz, two seconds on and four off, for the United States', () => {
    const request = ringbackRequest('us');
    expect(request.frequencies).toEqual([440, 480]);
    expect(request.schedule).toEqual({ onMs: 2000, offMs: 4000, repeat: true });
    expect(request.gain).toBeLessThanOrEqual(MAX_TONE_GAIN);
  });
});

describe('ringtone schedule', () => {
  it('is a 523 and 659 Hz double ring, 400 on, 200 off, 400 on, then 2000 off, repeated', () => {
    const request = ringtoneRequest();
    expect(request.frequencies).toEqual([523, 659]);
    expect(request.schedule).toEqual({
      onMs: 400,
      offMs: 200,
      repeat: true,
      after: [{ onMs: 400, offMs: 2000 }],
    });
    expect(request.fadeMs).toBe(15);
    expect(request.gain).toBeGreaterThan(0.1);
    expect(request.gain).toBeLessThanOrEqual(0.18);
  });

  it('is a short 440 Hz beep every eight seconds for a waiting call', () => {
    const request = waitingToneRequest();
    expect(request.frequencies).toEqual([440]);
    expect(request.schedule).toEqual({ onMs: 300, offMs: 7700, repeat: true });
    expect(request.gain).toBe(0.12);
  });
});

describe('rendered samples', () => {
  it('lays the two ring bursts and the long pause on the timeline, quiet outside the bursts', () => {
    const samples = renderTone(ringtoneRequest(), SAMPLE_RATE);
    const at = (ms: number) => Math.round((ms * SAMPLE_RATE) / 1000);
    expect(samples).toHaveLength(at(3000));
    expect(peak(samples.subarray(at(0), at(400)))).toBeGreaterThan(0.1);
    expect(peak(samples.subarray(at(400), at(600)))).toBe(0);
    expect(peak(samples.subarray(at(600), at(1000)))).toBeGreaterThan(0.1);
    expect(peak(samples.subarray(at(1000), at(3000)))).toBe(0);
    expect(peak(samples)).toBeLessThanOrEqual(0.18 + 1e-6);
    expect(samples[at(600)]).toBeCloseTo(0, 6);
    expect(samples[at(1000) - 1]).toBeCloseTo(0, 6);
  });

  it('keeps the two rings alike and never above the ceiling even when asked for more', () => {
    const samples = renderTone({ ...ringtoneRequest(), gain: 1 }, SAMPLE_RATE);
    const at = (ms: number) => Math.round((ms * SAMPLE_RATE) / 1000);
    expect(peak(samples)).toBeLessThanOrEqual(MAX_TONE_GAIN + 1e-6);
    expect(samples.subarray(at(0), at(400))).toEqual(samples.subarray(at(600), at(1000)));
  });

  it('fills one cycle, silent in the pause, never above the gain ceiling', () => {
    for (const region of ['europe', 'us'] as const) {
      const request = ringbackRequest(region);
      const samples = renderTone(request, SAMPLE_RATE);
      const onSamples = (request.schedule.onMs * SAMPLE_RATE) / 1000;
      expect(samples).toHaveLength(
        ((request.schedule.onMs + request.schedule.offMs) * SAMPLE_RATE) / 1000,
      );
      expect(peak(samples)).toBeGreaterThan(0.05);
      expect(peak(samples)).toBeLessThanOrEqual(MAX_TONE_GAIN);
      expect(peak(samples.subarray(onSamples))).toBe(0);
    }
  });

  it('starts and ends at silence so a tone does not click', () => {
    for (const symbol of ['1', '#', 'D']) {
      const request = keyToneRequest(symbol);
      if (request === null) {
        throw new Error('missing tone');
      }
      const samples = renderTone(request, SAMPLE_RATE);
      const fade = (request.fadeMs * SAMPLE_RATE) / 1000;
      expect(samples).toHaveLength((KEY_TONE_MS * SAMPLE_RATE) / 1000);
      expect(samples[0]).toBeCloseTo(0, 6);
      expect(samples.at(-1)).toBeCloseTo(0, 6);
      expect(peak(samples.subarray(0, 4))).toBeLessThan(
        peak(samples.subarray(fade, samples.length - fade)),
      );
      expect(peak(samples)).toBeLessThanOrEqual(MAX_TONE_GAIN);
    }
  });

  it('never exceeds the ceiling even when asked for more', () => {
    const request = { ...ringbackRequest('us'), gain: 1 };
    expect(peak(renderTone(request, SAMPLE_RATE))).toBeLessThanOrEqual(MAX_TONE_GAIN);
  });

  it('carries the requested frequency', () => {
    const request = {
      ...ringbackRequest('europe'),
      schedule: { onMs: 1000, offMs: 0, repeat: false },
    };
    const samples = renderTone(request, SAMPLE_RATE);
    let crossings = 0;
    for (let index = 1; index < samples.length; index += 1) {
      if ((samples[index - 1] ?? 0) < 0 && (samples[index] ?? 0) >= 0) {
        crossings += 1;
      }
    }
    expect(Math.abs(crossings - 425)).toBeLessThanOrEqual(2);
  });
});

describe('key tone player', () => {
  it('plays one tone of the right symbol per press and none for other keys', () => {
    const output = new FakeToneOutput();
    const player = new KeyTonePlayer(output);
    expect(player.play('7')).toBe(true);
    expect(player.play('x')).toBe(false);
    expect(player.play(' ')).toBe(false);
    expect(output.frequencies).toEqual([[852, 1209]]);
  });

  it('lets quick presses overlap but never more than four at once', () => {
    const output = new FakeToneOutput();
    const player = new KeyTonePlayer(output);
    for (const symbol of '123456789') {
      player.play(symbol);
      expect(output.sounding.length).toBeLessThanOrEqual(4);
    }
    expect(output.voices).toHaveLength(9);
    expect(output.sounding).toHaveLength(4);
    expect(output.voices[0]?.stopped).toBe(true);
    expect(output.voices[8]?.stopped).toBe(false);
  });

  it('frees a place when a tone has finished', () => {
    const output = new FakeToneOutput();
    const player = new KeyTonePlayer(output);
    for (const symbol of '1234') {
      player.play(symbol);
    }
    output.finish(0);
    player.play('5');
    expect(output.voices.filter((voice) => voice.stopped)).toHaveLength(0);
    expect(output.sounding).toHaveLength(4);
  });
});

import { describe, expect, it, vi } from 'vitest';
import { ringbackRequest, keyToneRequest } from './tones';
import type {
  ToneBuffer,
  ToneContext,
  ToneGainNode,
  ToneNode,
  ToneParam,
  ToneRequest,
  ToneSourceNode,
} from './types';
import { WebAudioOutput } from './webAudio';

class FakeParam implements ToneParam {
  value = 1;
  readonly events: string[] = [];

  cancelScheduledValues(): void {
    this.events.push('cancel');
  }

  setValueAtTime(value: number, time: number): void {
    this.events.push(`set ${String(value)} @${String(time)}`);
  }

  linearRampToValueAtTime(value: number, time: number): void {
    this.events.push(`ramp ${String(value)} @${String(time)}`);
  }
}

class FakeNode implements ToneNode {
  readonly targets: ToneNode[] = [];
  disconnected = false;

  connect(destination: ToneNode): void {
    this.targets.push(destination);
  }

  disconnect(): void {
    this.disconnected = true;
  }
}

class FakeGain extends FakeNode implements ToneGainNode {
  readonly gain = new FakeParam();
}

class FakeSource extends FakeNode implements ToneSourceNode {
  buffer: ToneBuffer | null = null;
  loop = false;
  onended: (() => unknown) | null = null;
  startedAt: number | null = null;
  stoppedAt: number | null = null;

  start(when = 0): void {
    this.startedAt = when;
  }

  stop(when = 0): void {
    this.stoppedAt = when;
  }
}

class FakeContext implements ToneContext {
  currentTime = 5;
  readonly sampleRate = 8000;
  state = 'running';
  readonly destination = new FakeNode();
  readonly sources: FakeSource[] = [];
  readonly gains: FakeGain[] = [];
  readonly lengths: number[] = [];
  resumed = 0;
  resumeResult: Promise<void> = Promise.resolve();

  resume(): Promise<void> {
    this.resumed += 1;
    return this.resumeResult;
  }

  createBuffer(_channels: number, length: number): ToneBuffer {
    this.lengths.push(length);
    const data = new Float32Array(length);
    return { getChannelData: () => data };
  }

  createBufferSource(): ToneSourceNode {
    const source = new FakeSource();
    this.sources.push(source);
    return source;
  }

  createGain(): ToneGainNode {
    const gain = new FakeGain();
    this.gains.push(gain);
    return gain;
  }
}

function output(context: FakeContext | null = new FakeContext()) {
  const open = vi.fn(() => context);
  return { context, open, output: new WebAudioOutput(open) };
}

function startRingback(): ToneRequest {
  return ringbackRequest('europe');
}

describe('web audio output', () => {
  it('opens one context lazily and shares it', () => {
    const { context, open, output: tones } = output();
    expect(open).not.toHaveBeenCalled();
    tones.start(startRingback());
    tones.start(keyToneRequest('1') ?? startRingback());
    expect(open).toHaveBeenCalledTimes(1);
    expect(context?.sources).toHaveLength(2);
  });

  it('loops a repeating tone through a gain node into the destination', () => {
    const { context, output: tones } = output();
    tones.start(startRingback());
    const [source] = context?.sources ?? [];
    expect(source?.loop).toBe(true);
    expect(source?.startedAt).toBe(0);
    expect(context?.lengths).toEqual([40000]);
    expect(source?.targets).toEqual(context?.gains);
    expect(context?.gains[0]?.targets).toEqual([context?.destination]);
  });

  it('plays a key tone once, and reports when it has ended', () => {
    const { context, output: tones } = output();
    const onEnded = vi.fn();
    tones.start(keyToneRequest('5', onEnded) ?? startRingback());
    const [source] = context?.sources ?? [];
    expect(source?.loop).toBe(false);
    expect(onEnded).not.toHaveBeenCalled();
    source?.onended?.();
    expect(onEnded).toHaveBeenCalledTimes(1);
    expect(source?.disconnected).toBe(true);
  });

  it('fades out on stop, once', () => {
    const { context, output: tones } = output();
    const handle = tones.start(startRingback());
    handle.stop();
    handle.stop();
    const [source] = context?.sources ?? [];
    expect(source?.stoppedAt).toBeGreaterThan(5);
    expect(context?.gains[0]?.gain.events).toEqual([
      'cancel',
      'set 1 @5',
      expect.stringMatching(/^ramp 0 @5\.0/),
    ]);
  });

  it('resumes a suspended context and ignores a refused resume', async () => {
    const context = new FakeContext();
    context.state = 'suspended';
    context.resumeResult = Promise.reject(new Error('not allowed'));
    const { output: tones } = output(context);
    tones.prepare();
    tones.start(startRingback());
    await Promise.resolve();
    expect(context.resumed).toBe(2);
    expect(context.sources).toHaveLength(1);
  });

  it('does not resume a running context', () => {
    const { context, output: tones } = output();
    tones.prepare();
    expect(context?.resumed).toBe(0);
  });

  it('stays silent and keeps working without an audio context', () => {
    const { output: tones } = output(null);
    expect(() => {
      tones.prepare();
      tones.start(startRingback()).stop();
    }).not.toThrow();
  });

  it('stays silent when the context cannot be opened or a node throws', () => {
    const failing = new WebAudioOutput(() => {
      throw new Error('blocked');
    });
    expect(() => {
      failing.start(startRingback()).stop();
    }).not.toThrow();
    const context = new FakeContext();
    context.createBufferSource = () => {
      throw new Error('broken');
    };
    expect(() => {
      new WebAudioOutput(() => context).start(startRingback()).stop();
    }).not.toThrow();
  });
});

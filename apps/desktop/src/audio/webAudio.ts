import { renderTone } from './tones';
import type { OpenToneContext, ToneContext, ToneHandle, ToneOutput, ToneRequest } from './types';

const STOP_FADE_SECONDS = 0.03;

const SILENT: ToneHandle = {
  stop: () => undefined,
};

function attempt<T>(action: () => T, fallback: T): T {
  try {
    return action();
  } catch {
    return fallback;
  }
}

function wake(context: ToneContext): void {
  if (context.state === 'suspended') {
    attempt(() => {
      context.resume().catch(() => undefined);
    }, undefined);
  }
}

function play(context: ToneContext, request: ToneRequest): ToneHandle {
  const samples = renderTone(request, context.sampleRate);
  const buffer = context.createBuffer(1, samples.length, context.sampleRate);
  buffer.getChannelData(0).set(samples);
  const source = context.createBufferSource();
  source.buffer = buffer;
  source.loop = request.schedule.repeat;
  const gain = context.createGain();
  source.connect(gain);
  gain.connect(context.destination);
  source.onended = () => {
    attempt(() => {
      source.disconnect();
      gain.disconnect();
    }, undefined);
    request.onEnded?.();
  };
  source.start();
  let stopped = false;
  return {
    stop: () => {
      if (stopped) {
        return;
      }
      stopped = true;
      attempt(() => {
        const now = context.currentTime;
        gain.gain.cancelScheduledValues(now);
        gain.gain.setValueAtTime(1, now);
        gain.gain.linearRampToValueAtTime(0, now + STOP_FADE_SECONDS);
        source.stop(now + STOP_FADE_SECONDS);
      }, undefined);
    },
  };
}

export function openAudioContext(): ToneContext | null {
  return typeof AudioContext === 'undefined' ? null : new AudioContext();
}

export class WebAudioOutput implements ToneOutput {
  private context: ToneContext | null = null;

  constructor(private readonly open: OpenToneContext) {}

  prepare(): void {
    const context = this.acquire();
    if (context !== null) {
      wake(context);
    }
  }

  start(request: ToneRequest): ToneHandle {
    const context = this.acquire();
    if (context === null) {
      return SILENT;
    }
    wake(context);
    return attempt(() => play(context, request), SILENT);
  }

  private acquire(): ToneContext | null {
    this.context ??= attempt(this.open, null);
    return this.context;
  }
}

export const webAudioOutput: ToneOutput = new WebAudioOutput(openAudioContext);

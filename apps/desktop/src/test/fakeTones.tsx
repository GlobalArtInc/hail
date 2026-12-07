import { render } from '@testing-library/react';
import type { RenderResult } from '@testing-library/react';
import { App } from '../App';
import { ToneOutputProvider } from '../audio/react';
import type { ToneHandle, ToneOutput, ToneRequest } from '../audio/types';
import type { AppSnapshot } from '../backend/types';
import { FakeBackend } from './fakeBackend';

interface Voice {
  readonly request: ToneRequest;
  stopped: boolean;
  ended: boolean;
}

export class FakeToneOutput implements ToneOutput {
  readonly voices: Voice[] = [];
  prepared = 0;

  prepare(): void {
    this.prepared += 1;
  }

  start(request: ToneRequest): ToneHandle {
    const voice: Voice = { request, stopped: false, ended: false };
    this.voices.push(voice);
    return {
      stop: () => {
        voice.stopped = true;
      },
    };
  }

  get requests(): readonly ToneRequest[] {
    return this.voices.map((voice) => voice.request);
  }

  get frequencies(): readonly (readonly number[])[] {
    return this.voices.map((voice) => voice.request.frequencies);
  }

  get sounding(): readonly ToneRequest[] {
    return this.voices
      .filter((voice) => !voice.stopped && !voice.ended)
      .map((voice) => voice.request);
  }

  finish(index: number): void {
    const voice = this.voices[index];
    if (voice !== undefined) {
      voice.ended = true;
      voice.request.onEnded?.();
    }
  }
}

interface TonedApp {
  readonly backend: FakeBackend;
  readonly tones: FakeToneOutput;
  readonly view: RenderResult;
}

export function openToned(snapshot: AppSnapshot, hash: string): TonedApp {
  window.location.hash = hash;
  const backend = new FakeBackend(snapshot);
  const tones = new FakeToneOutput();
  const view = render(
    <ToneOutputProvider output={tones}>
      <App backend={backend} showDevTools={false} />
    </ToneOutputProvider>,
  );
  return { backend, tones, view };
}

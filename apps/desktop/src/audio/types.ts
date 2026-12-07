export type RingbackRegion = 'europe' | 'us';

export interface SoundPreferences {
  readonly keyTones: boolean;
  readonly ringback: boolean;
  readonly ringtone: boolean;
  readonly region: RingbackRegion;
}

export interface ToneBurst {
  readonly onMs: number;
  readonly offMs: number;
}

export interface ToneSchedule extends ToneBurst {
  readonly repeat: boolean;
  readonly after?: readonly ToneBurst[];
}

export interface ToneRequest {
  readonly frequencies: readonly number[];
  readonly gain: number;
  readonly fadeMs: number;
  readonly schedule: ToneSchedule;
  readonly onEnded?: (() => void) | undefined;
}

export interface ToneHandle {
  stop(): void;
}

export interface ToneOutput {
  prepare(): void;
  start(request: ToneRequest): ToneHandle;
}

export interface ToneNode {
  connect(destination: ToneNode): unknown;
  disconnect(): void;
}

export interface ToneParam {
  value: number;
  cancelScheduledValues(startTime: number): unknown;
  setValueAtTime(value: number, startTime: number): unknown;
  linearRampToValueAtTime(value: number, endTime: number): unknown;
}

export interface ToneGainNode extends ToneNode {
  readonly gain: ToneParam;
}

export interface ToneBuffer {
  getChannelData(channel: number): Float32Array;
}

export interface ToneSourceNode extends ToneNode {
  buffer: ToneBuffer | null;
  loop: boolean;
  onended: ((event: Event) => unknown) | null;
  start(when?: number): void;
  stop(when?: number): void;
}

export interface ToneContext {
  readonly currentTime: number;
  readonly sampleRate: number;
  readonly state: string;
  readonly destination: ToneNode;
  resume(): Promise<void>;
  createBuffer(channels: number, length: number, sampleRate: number): ToneBuffer;
  createBufferSource(): ToneSourceNode;
  createGain(): ToneGainNode;
}

export type OpenToneContext = () => ToneContext | null;

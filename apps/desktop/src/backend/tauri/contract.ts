import type { CoreStatus } from '../types';

export const CORE_START_COMMAND = 'core_start';
export const CORE_STATUS_COMMAND = 'core_status';
export const TRAY_SET_STATE_COMMAND = 'tray_set_state';
export const WINDOW_SHOW_INCOMING_COMMAND = 'window_show_incoming';
export const WINDOW_HIDE_INCOMING_COMMAND = 'window_hide_incoming';
export const CORE_EVENT_NAME = 'hail://core-event';
export const DIALER_TAKE_PREFILL_COMMAND = 'dialer_take_prefill';
export const DIALER_PREFILL_EVENT_NAME = 'hail://dialer-prefill';
export const MAX_DIAL_LINK_LENGTH = 512;

export const MAIN_WINDOW_LABEL = 'main';
export const INCOMING_WINDOW_LABEL = 'incoming';

export type TrayState = 'registered' | 'unregistered' | 'offline' | 'update';

export type CommandErrorCode = 'failed' | 'stopping' | 'invalid_argument' | 'forbidden';

export interface CoreStatusPayload {
  readonly status: CoreStatus;
  readonly dataDirReady: boolean;
}

export interface CoreStartedPayload {
  readonly kind: 'started';
}

export interface CoreSettingsChangedPayload {
  readonly kind: 'settings_changed';
  readonly key: string;
}

export interface CoreEventsSkippedPayload {
  readonly kind: 'events_skipped';
  readonly count: number;
}

export interface CoreUnknownPayload {
  readonly kind: 'unknown';
}

export type CoreEventPayload =
  CoreStartedPayload | CoreSettingsChangedPayload | CoreEventsSkippedPayload | CoreUnknownPayload;

export type DialPrefillKind = 'number' | 'sip';

export interface DialPrefillPayload {
  readonly kind: DialPrefillKind;
  readonly target: string;
  readonly display: string;
}

const STATUSES: readonly CoreStatus[] = ['stopped', 'starting', 'running', 'failed'];

const COMMAND_ERROR_CODES: readonly CommandErrorCode[] = [
  'failed',
  'stopping',
  'invalid_argument',
  'forbidden',
];

function findStatus(value: unknown): CoreStatus | null {
  return STATUSES.find((status) => status === value) ?? null;
}

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

export function parseCoreStatus(value: unknown): CoreStatusPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const status = findStatus(value.status);
  const { dataDirReady } = value;
  if (status === null || typeof dataDirReady !== 'boolean') {
    return null;
  }
  return { status, dataDirReady };
}

export function parseCoreEvent(value: unknown): CoreEventPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const { kind } = value;
  if (kind === 'started' || kind === 'unknown') {
    return { kind };
  }
  if (kind === 'settings_changed' && typeof value.key === 'string') {
    return { kind, key: value.key };
  }
  if (
    kind === 'events_skipped' &&
    typeof value.count === 'number' &&
    Number.isInteger(value.count) &&
    value.count >= 0
  ) {
    return { kind, count: value.count };
  }
  return null;
}

export function parseCommandError(value: unknown): CommandErrorCode | null {
  return COMMAND_ERROR_CODES.find((code) => code === value) ?? null;
}

function isLinkText(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    value.length <= MAX_DIAL_LINK_LENGTH &&
    /^[\x21-\x7e]+$/.test(value)
  );
}

export function parseDialPrefill(value: unknown): DialPrefillPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const { kind, target, display } = value;
  if ((kind !== 'number' && kind !== 'sip') || !isLinkText(target) || !isLinkText(display)) {
    return null;
  }
  return { kind, target, display };
}

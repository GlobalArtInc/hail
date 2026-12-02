import type { CoreStatus } from '../types';

export const CORE_START_COMMAND = 'core_start';
export const CORE_STATUS_COMMAND = 'core_status';
export const CORE_EVENT_NAME = 'hail://core-event';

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

export type CoreEventPayload =
  CoreStartedPayload | CoreSettingsChangedPayload | CoreEventsSkippedPayload;

const STATUSES: readonly string[] = ['stopped', 'starting', 'running', 'failed'];

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

export function parseCoreStatus(value: unknown): CoreStatusPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const { status, dataDirReady } = value;
  if (
    typeof status !== 'string' ||
    !STATUSES.includes(status) ||
    typeof dataDirReady !== 'boolean'
  ) {
    return null;
  }
  return { status: status as CoreStatus, dataDirReady };
}

export function parseCoreEvent(value: unknown): CoreEventPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const { kind } = value;
  if (kind === 'started') {
    return { kind };
  }
  if (kind === 'settings_changed' && typeof value.key === 'string') {
    return { kind, key: value.key };
  }
  if (kind === 'events_skipped' && typeof value.count === 'number') {
    return { kind, count: value.count };
  }
  return null;
}

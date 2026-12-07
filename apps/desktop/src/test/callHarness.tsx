import { render } from '@testing-library/react';
import { vi } from 'vitest';
import { App } from '../App';
import { MARCUS, PRIYA, SALES_LINE_ID, baseSnapshot, makeCall } from '../backend/mock/fixtures';
import type { AppSnapshot, Call, IncomingCall } from '../backend/types';
import { FakeBackend } from './fakeBackend';

export const NOW_MS = 1_767_268_800_000;

export function talking(id: string, overrides: Partial<Call> = {}): Call {
  return makeCall(id, MARCUS, SALES_LINE_ID, { elapsedSeconds: 65, ...overrides });
}

export function other(id: string, overrides: Partial<Call> = {}): Call {
  return makeCall(id, PRIYA, SALES_LINE_ID, { line: 1, ...overrides });
}

export function ringing(id: string, overrides: Partial<IncomingCall> = {}): IncomingCall {
  return { id, party: PRIYA, accountId: SALES_LINE_ID, ...overrides };
}

export function snapshotWith(
  calls: readonly Call[],
  overrides: Partial<AppSnapshot> = {},
): AppSnapshot {
  return {
    ...baseSnapshot(),
    user: null,
    calls,
    focusedCallId: calls[0]?.id ?? null,
    ...overrides,
  };
}

export function open(snapshot: AppSnapshot, hash: string): FakeBackend {
  window.location.hash = hash;
  const backend = new FakeBackend(snapshot);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

export function mockNative(): void {
  vi.doMock('../backend/tauri/native', () => ({
    takeDialPrefill: () => Promise.resolve({ ok: true, prefill: null }),
    onDialPrefill: () => Promise.resolve(() => undefined),
  }));
}

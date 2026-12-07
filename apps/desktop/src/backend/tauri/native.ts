import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  DIALER_PREFILL_EVENT_NAME,
  DIALER_TAKE_PREFILL_COMMAND,
  TRAY_SET_STATE_COMMAND,
  WINDOW_HIDE_INCOMING_COMMAND,
  parseCommandError,
  parseDialPrefill,
} from './contract';
import type { CommandErrorCode, DialPrefillPayload, TrayState } from './contract';

export interface NativeSuccess {
  readonly ok: true;
}

export interface NativeFailure {
  readonly ok: false;
  readonly code: CommandErrorCode;
}

export type NativeResult = NativeSuccess | NativeFailure;

export interface PrefillTaken {
  readonly ok: true;
  readonly prefill: DialPrefillPayload | null;
}

export type PrefillResult = PrefillTaken | NativeFailure;

async function run(
  command: string,
  args?: Readonly<Record<string, unknown>>,
): Promise<NativeResult> {
  try {
    await invoke<unknown>(command, args);
    return { ok: true };
  } catch (error) {
    return { ok: false, code: parseCommandError(error) ?? 'failed' };
  }
}

export function setTrayState(state: TrayState): Promise<NativeResult> {
  return run(TRAY_SET_STATE_COMMAND, { state });
}

export function hideIncomingWindow(): Promise<NativeResult> {
  return run(WINDOW_HIDE_INCOMING_COMMAND);
}

export async function takeDialPrefill(): Promise<PrefillResult> {
  let taken: unknown;
  try {
    taken = await invoke<unknown>(DIALER_TAKE_PREFILL_COMMAND);
  } catch (error) {
    return { ok: false, code: parseCommandError(error) ?? 'failed' };
  }
  if (taken === null) {
    return { ok: true, prefill: null };
  }
  const prefill = parseDialPrefill(taken);
  return prefill === null ? { ok: false, code: 'failed' } : { ok: true, prefill };
}

export async function onDialPrefill(hint: () => void): Promise<() => void> {
  return listen<unknown>(DIALER_PREFILL_EVENT_NAME, () => {
    hint();
  });
}

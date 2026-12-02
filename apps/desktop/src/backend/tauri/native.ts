import { invoke } from '@tauri-apps/api/core';
import {
  TRAY_SET_STATE_COMMAND,
  WINDOW_HIDE_INCOMING_COMMAND,
  WINDOW_SHOW_INCOMING_COMMAND,
  parseCommandError,
} from './contract';
import type { CommandErrorCode, TrayState } from './contract';

export interface NativeSuccess {
  readonly ok: true;
}

export interface NativeFailure {
  readonly ok: false;
  readonly code: CommandErrorCode;
}

export type NativeResult = NativeSuccess | NativeFailure;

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

export function showIncomingWindow(): Promise<NativeResult> {
  return run(WINDOW_SHOW_INCOMING_COMMAND);
}

export function hideIncomingWindow(): Promise<NativeResult> {
  return run(WINDOW_HIDE_INCOMING_COMMAND);
}

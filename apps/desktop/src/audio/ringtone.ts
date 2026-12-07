import type { Call, IncomingCall } from '../backend/types';

export type IncomingSound = 'ringtone' | 'waiting';

function established(calls: readonly Call[]): boolean {
  return calls.some((call) => call.phase === 'talking' || call.phase === 'held');
}

export function incomingSound(
  incoming: readonly IncomingCall[],
  calls: readonly Call[],
): IncomingSound | null {
  if (incoming.length === 0) {
    return null;
  }
  if (established(calls) || incoming.every((call) => call.waiting === true)) {
    return 'waiting';
  }
  return 'ringtone';
}

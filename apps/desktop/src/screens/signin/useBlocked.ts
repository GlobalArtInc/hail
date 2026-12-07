import type { SignInState } from '../../backend/types';
import { useLock } from './useLock';
import type { Lock } from './useLock';

export interface Blocked {
  readonly lock: Lock;
  readonly blocked: boolean;
}

export function useBlocked(signIn: SignInState): Blocked {
  const lock = useLock(signIn.retryAtMs);
  return { lock, blocked: signIn.busy || lock.locked };
}

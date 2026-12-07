import { useEffect, useState } from 'react';
import { useSnapshot } from '../backend/react';
import type { BackendError } from '../backend/types';

export const GUARD_RELEASE_MS = 3000;

interface Armed {
  readonly signature: string;
  readonly error: BackendError | null;
}

export interface ActionGuard {
  readonly busy: boolean;
  run(action: () => void): void;
}

export function useActionGuard(signature: string): ActionGuard {
  const { error } = useSnapshot();
  const [armed, setArmed] = useState<Armed | null>(null);
  const busy = armed !== null && armed.signature === signature && armed.error === error;

  useEffect(() => {
    if (!busy) {
      return undefined;
    }
    const timer = setTimeout(() => {
      setArmed(null);
    }, GUARD_RELEASE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [busy]);

  return {
    busy,
    run: (action) => {
      if (busy) {
        return;
      }
      setArmed({ signature, error });
      action();
    },
  };
}

import { useCallback, useState } from 'react';
import type { ApiError } from '../api/errors';
import { isApiError } from '../api/errors';
import { useSessionContext } from '../app/SessionProvider';

export interface ActionState<A extends unknown[], R> {
  run: (...args: A) => Promise<R | undefined>;
  busy: boolean;
  error: ApiError | null;
  clear: () => void;
}

export function useAction<A extends unknown[], R>(
  action: (...args: A) => Promise<R>,
): ActionState<A, R> {
  const { expire } = useSessionContext();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);

  const run = useCallback(
    async (...args: A): Promise<R | undefined> => {
      setBusy(true);
      setError(null);
      try {
        return await action(...args);
      } catch (caught) {
        if (isApiError(caught)) {
          if (caught.status === 401) {
            expire();
          }
          setError(caught);
          return undefined;
        }
        throw caught;
      } finally {
        setBusy(false);
      }
    },
    [action, expire],
  );

  const clear = useCallback(() => {
    setError(null);
  }, []);

  return { run, busy, error, clear };
}

export function done<A extends unknown[]>(
  action: (...args: A) => Promise<void>,
): (...args: A) => Promise<true> {
  return async (...args: A): Promise<true> => {
    await action(...args);
    return true;
  };
}

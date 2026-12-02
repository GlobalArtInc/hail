import { useCallback, useRef, useState } from 'react';
import type { IdempotencyKey } from '../api/adminApi';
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

export function newIdempotencyKey(): IdempotencyKey {
  return crypto.randomUUID();
}

export function outcomeUnknown(error: unknown): boolean {
  if (!isApiError(error)) {
    return true;
  }
  return error.status === 0 || error.status === 408 || error.status === 429 || error.status >= 500;
}

export function useIdempotentAction<A extends unknown[], R>(
  action: (key: IdempotencyKey, ...args: A) => Promise<R>,
  createKey: () => IdempotencyKey = newIdempotencyKey,
): ActionState<A, R> {
  const keyRef = useRef<IdempotencyKey | null>(null);
  const keyed = useCallback(
    async (...args: A): Promise<R> => {
      keyRef.current ??= createKey();
      const key = keyRef.current;
      try {
        const result = await action(key, ...args);
        keyRef.current = null;
        return result;
      } catch (caught) {
        if (!outcomeUnknown(caught)) {
          keyRef.current = null;
        }
        throw caught;
      }
    },
    [action, createKey],
  );
  const state = useAction(keyed);
  const { clear: clearError } = state;
  const clear = useCallback(() => {
    keyRef.current = null;
    clearError();
  }, [clearError]);
  return { ...state, clear };
}

export function done<A extends unknown[]>(
  action: (...args: A) => Promise<void>,
): (...args: A) => Promise<true> {
  return async (...args: A): Promise<true> => {
    await action(...args);
    return true;
  };
}

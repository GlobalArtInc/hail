import { act, renderHook } from '@testing-library/react';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import type { IdempotencyKey } from '../api/adminApi';
import { problem } from '../api/errors';
import { MockAdminApi } from '../api/mock/MockAdminApi';
import { ApiProvider } from '../app/ApiProvider';
import { SessionProvider } from '../app/SessionProvider';
import { useIdempotentAction } from './useAction';

interface WrapperProps {
  children: ReactNode;
}

function Wrapper({ children }: WrapperProps) {
  return (
    <ApiProvider api={new MockAdminApi({ latencyMs: 0 })}>
      <SessionProvider>{children}</SessionProvider>
    </ApiProvider>
  );
}

function setup(outcomes: readonly (Error | null)[]) {
  const keys: IdempotencyKey[] = [];
  let counter = 0;
  const createKey = (): IdempotencyKey => {
    counter += 1;
    return `key-${String(counter)}`;
  };
  const action = (key: IdempotencyKey): Promise<string> => {
    const outcome = outcomes[keys.length] ?? null;
    keys.push(key);
    return outcome === null ? Promise.resolve('created') : Promise.reject(outcome);
  };
  const { result } = renderHook(() => useIdempotentAction(action, createKey), {
    wrapper: Wrapper,
  });
  const run = async (): Promise<void> => {
    await act(async () => {
      await result.current.run();
    });
  };
  return { keys, run, result };
}

describe('useIdempotentAction', () => {
  it('keeps the key while the outcome is unknown and takes a new one after success', async () => {
    const { keys, run } = setup([
      problem(0, 'network_error'),
      problem(503, 'service_unavailable'),
      null,
      null,
    ]);
    await run();
    await run();
    await run();
    await run();
    expect(keys).toEqual(['key-1', 'key-1', 'key-1', 'key-2']);
  });

  it('takes a new key after a final refusal and after the form is reset', async () => {
    const { keys, run, result } = setup([problem(422, 'validation_failed'), problem(0, 'x')]);
    await run();
    await run();
    act(() => {
      result.current.clear();
    });
    await run();
    expect(keys).toEqual(['key-1', 'key-2', 'key-3']);
  });
});

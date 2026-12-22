import { createContext, useContext, useEffect, useMemo, useSyncExternalStore } from 'react';
import type { ReactNode } from 'react';
import type { AppSnapshot, BackendActions, DevControls, HailBackend } from './types';

interface BackendProviderProps {
  readonly backend: HailBackend;
  readonly children: ReactNode;
}

const BackendContext = createContext<HailBackend | null>(null);

export function BackendProvider({ backend, children }: BackendProviderProps) {
  useEffect(() => {
    void backend.start();
    return () => {
      void backend.stop();
    };
  }, [backend]);
  return <BackendContext.Provider value={backend}>{children}</BackendContext.Provider>;
}

export function useBackend(): HailBackend {
  const backend = useContext(BackendContext);
  if (backend === null) {
    throw new Error('BackendProvider is missing');
  }
  return backend;
}

export function useSnapshot(): AppSnapshot {
  const backend = useBackend();
  return useSyncExternalStore(
    (listener) => backend.subscribe(listener),
    () => backend.getSnapshot(),
  );
}

export function useActions(): BackendActions {
  return useBackend().actions;
}

export function useDevControls(): DevControls | null {
  return useBackend().dev;
}

export function useAvatarUrl(userId: string | null, token: string | null): string | null {
  const backend = useBackend();
  return useMemo(
    () => (userId === null || token === null ? null : backend.avatarUrl(userId, token)),
    [backend, userId, token],
  );
}

import { createContext, useCallback, useContext, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import type { AdminApi } from '../api/adminApi';

interface ApiContextValue {
  api: AdminApi;
  epoch: number;
  refreshAll: () => void;
}

const ApiContext = createContext<ApiContextValue | null>(null);

export interface ApiProviderProps {
  api: AdminApi;
  children: ReactNode;
}

export function ApiProvider({ api, children }: ApiProviderProps) {
  const [epoch, setEpoch] = useState(0);
  const refreshAll = useCallback(() => {
    setEpoch((current) => current + 1);
  }, []);
  const value = useMemo(() => ({ api, epoch, refreshAll }), [api, epoch, refreshAll]);
  return <ApiContext.Provider value={value}>{children}</ApiContext.Provider>;
}

function useApiContext(): ApiContextValue {
  const value = useContext(ApiContext);
  if (value === null) {
    throw new Error('ApiProvider is missing');
  }
  return value;
}

export function useApi(): AdminApi {
  return useApiContext().api;
}

export function useEpoch(): number {
  return useApiContext().epoch;
}

export function useRefreshAll(): () => void {
  return useApiContext().refreshAll;
}

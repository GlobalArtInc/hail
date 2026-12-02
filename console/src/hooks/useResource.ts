import { useCallback, useEffect, useEffectEvent, useState } from 'react';
import { useEpoch } from '../app/ApiProvider';
import { useSessionContext } from '../app/SessionProvider';
import { isApiError } from '../api/errors';

export type ResourceStatus = 'loading' | 'success' | 'error';

export interface Resource<T> {
  status: ResourceStatus;
  data: T | null;
  error: unknown;
  refreshing: boolean;
  reload: () => void;
}

interface Settled<T> {
  key: string;
  token: string;
  status: 'success' | 'error';
  data: T | null;
  error: unknown;
}

export interface ResourceOptions {
  keepPrevious?: boolean;
}

export function useResource<T>(
  key: string,
  load: () => Promise<T>,
  options: ResourceOptions = {},
): Resource<T> {
  const epoch = useEpoch();
  const { expire } = useSessionContext();
  const [nonce, setNonce] = useState(0);
  const [settled, setSettled] = useState<Settled<T> | null>(null);
  const run = useEffectEvent(load);
  const onExpired = useEffectEvent(expire);
  const token = `${key}|${String(nonce)}|${String(epoch)}`;

  useEffect(() => {
    let active = true;
    run().then(
      (data) => {
        if (active) {
          setSettled({ key, token, status: 'success', data, error: null });
        }
      },
      (error: unknown) => {
        if (!active) {
          return;
        }
        if (isApiError(error) && error.status === 401) {
          onExpired();
          return;
        }
        setSettled((current) => ({
          key,
          token,
          status: 'error',
          data: current?.data ?? null,
          error,
        }));
      },
    );
    return () => {
      active = false;
    };
  }, [token, key]);

  const reload = useCallback(() => {
    setNonce((current) => current + 1);
  }, []);

  const current = settled?.token === token;
  const visible = settled?.key === key || options.keepPrevious === true ? settled : null;
  return {
    status: current ? settled.status : 'loading',
    data: visible?.data ?? null,
    error: current ? settled.error : null,
    refreshing: !current && visible?.data !== null && visible?.data !== undefined,
    reload,
  };
}

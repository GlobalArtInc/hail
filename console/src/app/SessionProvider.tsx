import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import type { Session } from '../api/contract';
import { isApiError } from '../api/errors';
import { useApi, useEpoch } from './ApiProvider';

export interface SessionLoading {
  status: 'loading';
}

export type AnonymousReason = 'none' | 'expired' | 'signed_out';

export interface SessionAnonymous {
  status: 'anonymous';
  reason: AnonymousReason;
}

export interface SessionFailed {
  status: 'error';
  error: unknown;
}

export interface SessionActive {
  status: 'authenticated';
  session: Session;
}

export type SessionState = SessionLoading | SessionAnonymous | SessionFailed | SessionActive;

interface SessionContextValue {
  state: SessionState;
  refresh: () => void;
  expire: () => void;
  signOut: () => Promise<void>;
  establish: (session: Session) => void;
}

const SessionContext = createContext<SessionContextValue | null>(null);

export interface SessionProviderProps {
  children: ReactNode;
}

export function SessionProvider({ children }: SessionProviderProps) {
  const api = useApi();
  const epoch = useEpoch();
  const [state, setState] = useState<SessionState>({ status: 'loading' });
  const [nonce, setNonce] = useState(0);

  useEffect(() => {
    let active = true;
    api.getSession().then(
      (session) => {
        if (active) {
          setState({ status: 'authenticated', session });
        }
      },
      (error: unknown) => {
        if (!active) {
          return;
        }
        if (isApiError(error) && error.status === 401) {
          setState({ status: 'anonymous', reason: 'none' });
        } else {
          setState({ status: 'error', error });
        }
      },
    );
    return () => {
      active = false;
    };
  }, [api, nonce, epoch]);

  const refresh = useCallback(() => {
    setNonce((current) => current + 1);
  }, []);

  const expire = useCallback(() => {
    setState({ status: 'anonymous', reason: 'expired' });
  }, []);

  const establish = useCallback((session: Session) => {
    setState({ status: 'authenticated', session });
  }, []);

  const signOut = useCallback(async () => {
    await api.signOut();
    setState({ status: 'anonymous', reason: 'signed_out' });
  }, [api]);

  const value = useMemo(
    () => ({ state, refresh, expire, signOut, establish }),
    [state, refresh, expire, signOut, establish],
  );
  return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}

export function useSessionContext(): SessionContextValue {
  const value = useContext(SessionContext);
  if (value === null) {
    throw new Error('SessionProvider is missing');
  }
  return value;
}

export function useSession(): Session {
  const { state } = useSessionContext();
  if (state.status !== 'authenticated') {
    throw new Error('useSession requires an authenticated session');
  }
  return state.session;
}

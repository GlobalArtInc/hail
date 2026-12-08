import { createContext, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useSnapshot } from '../backend/react';
import type { CallFailure } from '../backend/types';

export const CALL_FAILURE_VISIBLE_MS = 12000;

interface CallFailureNotice {
  readonly failure: CallFailure | null;
  readonly dismiss: () => void;
}

interface CallFailureProviderProps {
  readonly children: ReactNode;
}

const NONE: CallFailureNotice = {
  failure: null,
  dismiss: () => undefined,
};

const NoticeContext = createContext<CallFailureNotice>(NONE);

export function useCallFailureNotice(): CallFailureNotice {
  return useContext(NoticeContext);
}

export function CallFailureProvider({ children }: CallFailureProviderProps) {
  const { callFailure, calls, incoming } = useSnapshot();
  const [handled, setHandled] = useState(0);
  const known = useRef<ReadonlySet<string> | null>(null);
  const seq = callFailure?.seq ?? 0;
  const visible = callFailure !== null && seq > handled;
  const callKey = [...calls, ...incoming].map((call) => call.id).join('|');

  useEffect(() => {
    const current = new Set(callKey === '' ? [] : callKey.split('|'));
    const previous = known.current;
    known.current = current;
    if (previous !== null && [...current].some((id) => !previous.has(id))) {
      setHandled((value) => Math.max(value, seq));
    }
  }, [callKey, seq]);

  useEffect(() => {
    if (!visible) {
      return undefined;
    }
    const timer = setTimeout(() => {
      setHandled((value) => Math.max(value, seq));
    }, CALL_FAILURE_VISIBLE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [visible, seq]);

  const notice = useMemo<CallFailureNotice>(
    () => ({
      failure: visible ? callFailure : null,
      dismiss: () => {
        setHandled((value) => Math.max(value, seq));
      },
    }),
    [visible, callFailure, seq],
  );

  return <NoticeContext.Provider value={notice}>{children}</NoticeContext.Provider>;
}

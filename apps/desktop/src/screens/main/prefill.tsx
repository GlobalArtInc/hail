import { createContext, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useBackend, useSnapshot } from '../../backend/react';
import { onDialPrefill, takeDialPrefill } from '../../backend/tauri/native';
import { useNavigate, useRoute } from '../../router/route';

export interface DialPrefill {
  readonly id: number;
  readonly target: string;
  readonly display: string;
}

interface PrefillValue {
  readonly prefill: DialPrefill | null;
  readonly failed: boolean;
  clear(): void;
}

interface DialPrefillProviderProps {
  readonly active: boolean;
  readonly children: ReactNode;
}

const NONE: PrefillValue = {
  prefill: null,
  failed: false,
  clear: () => undefined,
};

const PrefillContext = createContext<PrefillValue>(NONE);

export function useDialPrefill(): PrefillValue {
  return useContext(PrefillContext);
}

export function DialPrefillProvider({ active, children }: DialPrefillProviderProps) {
  const backend = useBackend();
  const navigate = useNavigate();
  const hasCalls = useSnapshot().calls.length > 0;
  const onKeypad = useRoute() === 'keypad';
  const [prefill, setPrefill] = useState<DialPrefill | null>(null);
  const [failed, setFailed] = useState(false);
  const serial = useRef(0);
  const shown = useRef<number | null>(null);
  const listening = active && backend.kind === 'tauri';

  useEffect(() => {
    if (!listening) {
      return undefined;
    }
    let live = true;
    let unlisten: (() => void) | null = null;
    const take = async () => {
      const taken = await takeDialPrefill();
      if (!live) {
        return;
      }
      if (!taken.ok) {
        setFailed(true);
      } else if (taken.prefill !== null) {
        serial.current += 1;
        setFailed(false);
        setPrefill({
          id: serial.current,
          target: taken.prefill.target,
          display: taken.prefill.display,
        });
      }
    };
    void take();
    onDialPrefill(() => {
      void take();
    }).then(
      (off) => {
        if (live) {
          unlisten = off;
        } else {
          off();
        }
      },
      () => {
        if (live) {
          setFailed(true);
        }
      },
    );
    return () => {
      live = false;
      unlisten?.();
    };
  }, [listening]);

  const prefillId = prefill?.id ?? null;
  useEffect(() => {
    if (prefillId !== null && !hasCalls) {
      navigate('keypad');
    }
  }, [prefillId, hasCalls, navigate]);

  useEffect(() => {
    if (prefillId === null) {
      return;
    }
    if (onKeypad) {
      shown.current = prefillId;
    } else if (shown.current === prefillId) {
      setPrefill(null);
    }
  }, [prefillId, onKeypad]);

  const value = useMemo<PrefillValue>(
    () => ({
      prefill,
      failed,
      clear: () => {
        setPrefill(null);
        setFailed(false);
      },
    }),
    [prefill, failed],
  );
  return <PrefillContext.Provider value={value}>{children}</PrefillContext.Provider>;
}

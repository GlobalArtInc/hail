import { useEffect, useState } from 'react';

const TICK_MS = 1000;
const MS_PER_SECOND = 1000;

export interface Lock {
  readonly locked: boolean;
  readonly secondsLeft: number;
}

export function secondsUntil(deadlineMs: number, nowMs: number): number {
  return Math.max(0, Math.ceil((deadlineMs - nowMs) / MS_PER_SECOND));
}

export function useLock(retryAtMs: number | null): Lock {
  const [nowMs, setNowMs] = useState(() => Date.now());
  useEffect(() => {
    if (retryAtMs === null) {
      return undefined;
    }
    const tick = () => {
      setNowMs(Date.now());
    };
    const first = setTimeout(tick, 0);
    const end = setTimeout(tick, Math.max(0, retryAtMs - Date.now()));
    const timer = setInterval(tick, TICK_MS);
    return () => {
      clearTimeout(first);
      clearTimeout(end);
      clearInterval(timer);
    };
  }, [retryAtMs]);
  if (retryAtMs === null) {
    return { locked: false, secondsLeft: 0 };
  }
  const secondsLeft = secondsUntil(retryAtMs, nowMs);
  return { locked: secondsLeft > 0, secondsLeft };
}

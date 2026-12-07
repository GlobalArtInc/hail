import { useEffect, useState } from 'react';

const TICK_MS = 1000;

export function useCountdown(seconds: number | null): number | null {
  const [deadline] = useState(() => (seconds === null ? null : Date.now() + seconds * TICK_MS));
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (deadline === null) {
      return undefined;
    }
    const timer = setInterval(() => {
      const current = Date.now();
      setNow(current);
      if (current >= deadline) {
        clearInterval(timer);
      }
    }, TICK_MS);
    return () => {
      clearInterval(timer);
    };
  }, [deadline]);
  return deadline === null ? null : Math.max(0, Math.ceil((deadline - now) / TICK_MS));
}

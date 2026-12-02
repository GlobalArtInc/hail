import { useCallback, useState } from 'react';

export interface PagerState {
  cursor: string | undefined;
  index: number;
  hasPrevious: boolean;
  next: (cursor: string) => void;
  previous: () => void;
}

interface Stack {
  scope: string;
  cursors: (string | undefined)[];
}

export function useCursorPager(scope: string): PagerState {
  const [stack, setStack] = useState<Stack>({ scope, cursors: [undefined] });
  const current = stack.scope === scope ? stack.cursors : [undefined];
  const next = useCallback(
    (cursor: string) => {
      setStack((existing) => ({
        scope,
        cursors: [...(existing.scope === scope ? existing.cursors : [undefined]), cursor],
      }));
    },
    [scope],
  );
  const previous = useCallback(() => {
    setStack((existing) => ({
      scope,
      cursors: (existing.scope === scope ? existing.cursors : [undefined]).slice(0, -1),
    }));
  }, [scope]);
  const index = current.length - 1;
  return {
    cursor: current[index],
    index,
    hasPrevious: index > 0,
    next,
    previous: current.length > 1 ? previous : (): void => undefined,
  };
}

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';
import type { PagerState } from './useCursorPager';

export type UrlChanges = Readonly<Record<string, string>>;

const CURSOR = 'cursor';

export function parseChoice<T extends string>(value: string, choices: readonly T[]): T | undefined {
  return choices.find((choice) => choice === value);
}

function withChanges(current: URLSearchParams, changes: UrlChanges): URLSearchParams {
  const next = new URLSearchParams(current);
  for (const [name, value] of Object.entries(changes)) {
    if (value === '') {
      next.delete(name);
    } else {
      next.set(name, value);
    }
  }
  next.delete(CURSOR);
  return next;
}

function withCursors(current: URLSearchParams, cursors: readonly string[]): URLSearchParams {
  const next = new URLSearchParams(current);
  next.delete(CURSOR);
  for (const cursor of cursors) {
    next.append(CURSOR, cursor);
  }
  return next;
}

export interface UrlFilters {
  value: (name: string) => string;
  set: (changes: UrlChanges) => void;
  pager: PagerState;
}

export function useUrlFilters(): UrlFilters {
  const [params, setParams] = useSearchParams();
  const cursors = params.getAll(CURSOR);
  const set = useCallback(
    (changes: UrlChanges) => {
      setParams((current) => withChanges(current, changes), { replace: true });
    },
    [setParams],
  );
  const next = useCallback(
    (cursor: string) => {
      setParams((current) => withCursors(current, [...current.getAll(CURSOR), cursor]));
    },
    [setParams],
  );
  const previous = useCallback(() => {
    setParams((current) => withCursors(current, current.getAll(CURSOR).slice(0, -1)));
  }, [setParams]);
  return {
    value: (name: string): string => params.get(name) ?? '',
    set,
    pager: {
      cursor: cursors.at(-1),
      index: cursors.length,
      hasPrevious: cursors.length > 0,
      next,
      previous,
    },
  };
}

interface TextState {
  text: string;
  written: string;
  generation: number;
}

export function useUrlText(name: string, delayMs = 250): [string, (value: string) => void] {
  const [params, setParams] = useSearchParams();
  const fromUrl = params.get(name) ?? '';
  const [state, setState] = useState<TextState>({ text: fromUrl, written: fromUrl, generation: 0 });
  const timer = useRef<number | undefined>(undefined);
  const latestSetParams = useRef(setParams);

  useLayoutEffect(() => {
    latestSetParams.current = setParams;
  }, [setParams]);

  if (fromUrl !== state.written) {
    setState({ text: fromUrl, written: fromUrl, generation: state.generation + 1 });
  }

  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [state.generation],
  );

  const update = useCallback(
    (value: string) => {
      setState((current) => ({ ...current, text: value }));
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => {
        setState((current) => ({ ...current, written: value }));
        latestSetParams.current(
          (current) =>
            (current.get(name) ?? '') === value ? current : withChanges(current, { [name]: value }),
          { replace: true },
        );
      }, delayMs);
    },
    [delayMs, name],
  );

  return [state.text, update];
}

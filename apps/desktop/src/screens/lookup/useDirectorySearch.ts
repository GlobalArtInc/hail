import { useCallback, useEffect, useRef, useState } from 'react';
import type { DirectoryEntry, DirectorySearchResult, HailBackend } from '../../backend/types';

export type DirectoryProblemKind = 'rate-limited' | 'unavailable' | 'failed';

export interface DirectoryProblem {
  readonly id: number;
  readonly kind: DirectoryProblemKind;
  readonly retryAfterSecs: number | null;
}

export interface DirectoryView {
  readonly text: string | null;
  readonly entries: readonly DirectoryEntry[];
  readonly nextCursor: string | null;
  readonly loading: boolean;
  readonly problem: DirectoryProblem | null;
}

interface Request {
  readonly text: string;
  readonly cursor: string | null;
}

export interface DirectorySearch {
  readonly view: DirectoryView;
  readonly retry: () => void;
  readonly more: () => void;
}

const EMPTY: DirectoryView = {
  text: null,
  entries: [],
  nextCursor: null,
  loading: false,
  problem: null,
};

function waiting(text: string): DirectoryView {
  return { ...EMPTY, text, loading: true };
}

function merge(
  current: readonly DirectoryEntry[],
  added: readonly DirectoryEntry[],
): readonly DirectoryEntry[] {
  const known = new Set(current.map((entry) => entry.id));
  return [...current, ...added.filter((entry) => !known.has(entry.id))];
}

export function useDirectorySearch(
  backend: HailBackend,
  text: string | null,
  online: boolean,
): DirectorySearch {
  const [view, setView] = useState<DirectoryView>(EMPTY);
  const token = useRef(0);
  const problems = useRef(0);
  const last = useRef<Request | null>(null);
  const loaded = useRef<DirectoryView>(EMPTY);

  const show = useCallback((next: DirectoryView) => {
    loaded.current = next;
    setView(next);
  }, []);

  const launch = useCallback(
    (request: Request, keep: DirectoryView) => {
      const mine = ++token.current;
      last.current = request;
      const problem = (kind: DirectoryProblemKind, retryAfterSecs: number | null) => {
        problems.current += 1;
        show({
          ...keep,
          text: request.text,
          loading: false,
          problem: { id: problems.current, kind, retryAfterSecs },
        });
      };
      const settle = (result: DirectorySearchResult) => {
        if (mine !== token.current || result.status === 'superseded') {
          return;
        }
        if (result.status === 'ok') {
          show({
            text: request.text,
            entries: merge(keep.entries, result.contacts),
            nextCursor: result.nextCursor,
            loading: false,
            problem: null,
          });
          return;
        }
        problem(result.status, result.retryAfterSecs);
      };
      backend
        .searchDirectory({ text: request.text, cursor: request.cursor, limit: null })
        .then(settle, () => {
          if (mine === token.current) {
            problem('failed', null);
          }
        });
    },
    [backend, show],
  );

  const send = useCallback(
    (request: Request, keep: DirectoryView) => {
      show({ ...keep, text: request.text, loading: true, problem: null });
      launch(request, keep);
    },
    [launch, show],
  );

  const active = text !== null && online;
  useEffect(() => {
    if (text === null || !online) {
      token.current += 1;
      last.current = null;
      loaded.current = EMPTY;
      return;
    }
    launch({ text, cursor: null }, EMPTY);
  }, [text, online, launch]);

  useEffect(
    () => () => {
      token.current += 1;
    },
    [],
  );

  const retry = useCallback(() => {
    const request = last.current;
    if (request === null) {
      return;
    }
    send(request, request.cursor === null ? EMPTY : loaded.current);
  }, [send]);

  const more = useCallback(() => {
    const current = loaded.current;
    if (text === null || current.nextCursor === null || current.loading) {
      return;
    }
    send({ text, cursor: current.nextCursor }, current);
  }, [send, text]);

  let shown = EMPTY;
  if (active) {
    shown = view.text === text ? view : waiting(text);
  }
  return { view: shown, retry, more };
}

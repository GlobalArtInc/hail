import { useCallback, useEffect, useRef, useState } from 'react';
import type { HailBackend, HistoryEntry } from '../../backend/types';

export type HistoryProblem = 'load' | 'more' | 'delete';

export interface HistoryView {
  readonly entries: readonly HistoryEntry[];
  readonly nextCursor: string | null;
  readonly loading: boolean;
  readonly loaded: boolean;
  readonly problem: HistoryProblem | null;
}

export interface HistoryList {
  readonly view: HistoryView;
  readonly more: () => void;
  readonly retry: () => void;
  readonly remove: (id: string) => void;
  readonly dismiss: () => void;
}

const START: HistoryView = {
  entries: [],
  nextCursor: null,
  loading: true,
  loaded: false,
  problem: null,
};

function append(
  current: readonly HistoryEntry[],
  added: readonly HistoryEntry[],
): readonly HistoryEntry[] {
  const known = new Set(current.map((entry) => entry.id));
  return [...current, ...added.filter((entry) => !known.has(entry.id))];
}

export function useHistoryList(
  backend: HailBackend,
  search: string | null,
  changed: unknown,
): HistoryList {
  const [view, setView] = useState<HistoryView>(START);
  const token = useRef(0);
  const current = useRef<HistoryView>(START);

  const show = useCallback((next: HistoryView) => {
    current.current = next;
    setView(next);
  }, []);

  const first = useCallback(() => {
    const mine = ++token.current;
    show({ ...current.current, loading: true, problem: null });
    backend.historyPage({ cursor: null, search }).then(
      (page) => {
        if (mine === token.current) {
          show({
            entries: page.entries,
            nextCursor: page.nextCursor,
            loading: false,
            loaded: true,
            problem: null,
          });
        }
      },
      () => {
        if (mine === token.current) {
          show({ ...current.current, loading: false, problem: 'load' });
        }
      },
    );
  }, [backend, search, show]);

  useEffect(() => {
    first();
    return () => {
      token.current += 1;
    };
  }, [first, changed]);

  const more = useCallback(() => {
    const base = current.current;
    if (base.nextCursor === null || base.loading) {
      return;
    }
    const mine = ++token.current;
    show({ ...base, loading: true, problem: null });
    backend.historyPage({ cursor: base.nextCursor, search }).then(
      (page) => {
        if (mine === token.current) {
          show({
            entries: append(current.current.entries, page.entries),
            nextCursor: page.nextCursor,
            loading: false,
            loaded: true,
            problem: null,
          });
        }
      },
      () => {
        if (mine === token.current) {
          show({ ...current.current, loading: false, problem: 'more' });
        }
      },
    );
  }, [backend, search, show]);

  const remove = useCallback(
    (id: string) => {
      backend.deleteHistoryEntry(id).then(
        () => {
          const base = current.current;
          show({ ...base, entries: base.entries.filter((entry) => entry.id !== id) });
        },
        () => {
          show({ ...current.current, problem: 'delete' });
        },
      );
    },
    [backend, show],
  );

  const retry = useCallback(() => {
    if (current.current.problem === 'more') {
      more();
    } else {
      first();
    }
  }, [first, more]);

  const dismiss = useCallback(() => {
    show({ ...current.current, problem: null });
  }, [show]);

  return { view, more, retry, remove, dismiss };
}

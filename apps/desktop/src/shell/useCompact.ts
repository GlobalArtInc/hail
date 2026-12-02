import { useSyncExternalStore } from 'react';

const COMPACT_QUERY = '(max-width: 639px)';

function subscribe(listener: () => void): () => void {
  const list = window.matchMedia(COMPACT_QUERY);
  list.addEventListener('change', listener);
  return () => {
    list.removeEventListener('change', listener);
  };
}

function matches(): boolean {
  return window.matchMedia(COMPACT_QUERY).matches;
}

export function useCompact(): boolean {
  return useSyncExternalStore(subscribe, matches);
}

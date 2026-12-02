import { useState } from 'react';
import type { Page } from '../api/contract';
import type { ApiError } from '../api/errors';
import { useAction } from './useAction';
import { useResource } from './useResource';
import type { ResourceStatus } from './useResource';

export interface LoadMoreList<T> {
  items: readonly T[];
  status: ResourceStatus;
  error: unknown;
  hasMore: boolean;
  loadingMore: boolean;
  moreError: ApiError | null;
  loadMore: () => void;
  reload: () => void;
}

interface ExtraPages<T> {
  key: string;
  first: Page<T> | null;
  pages: readonly Page<T>[];
}

export function useLoadMore<T>(
  key: string,
  load: (cursor: string | undefined) => Promise<Page<T>>,
): LoadMoreList<T> {
  const first = useResource(key, () => load(undefined));
  const [extra, setExtra] = useState<ExtraPages<T>>({ key, first: null, pages: [] });
  const more = useAction(load);
  const pages = extra.key === key && extra.first === first.data ? extra.pages : [];
  const last = pages.at(-1) ?? first.data;

  const loadMore = (): void => {
    const cursor = last?.next_cursor ?? null;
    const source = first.data;
    if (cursor === null || source === null) {
      return;
    }
    void more.run(cursor).then((page) => {
      if (page === undefined) {
        return;
      }
      setExtra((current) => ({
        key,
        first: source,
        pages: [...(current.key === key && current.first === source ? current.pages : []), page],
      }));
    });
  };

  return {
    items: [first.data, ...pages].flatMap((page) => page?.items ?? []),
    status: first.status,
    error: first.error,
    hasMore: (last?.next_cursor ?? null) !== null,
    loadingMore: more.busy,
    moreError: more.error,
    loadMore,
    reload: first.reload,
  };
}

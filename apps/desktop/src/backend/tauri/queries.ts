import { invoke } from '@tauri-apps/api/core';
import type {
  AppSnapshot,
  DirectoryQuery,
  DirectorySearchResult,
  HistoryPageQuery,
  HistoryPageResult,
} from '../types';
import {
  DIRECTORY_SEARCH_COMMAND,
  HISTORY_CLEAR_COMMAND,
  HISTORY_DELETE_COMMAND,
  HISTORY_MARK_SEEN_COMMAND,
  HISTORY_PAGE_COMMAND,
} from './contract';
import type { WireHistory, WireHistoryEntry, WireHistoryPage } from './contract';
import {
  newMissedCount,
  parseDirectoryResult,
  parseHistoryPage,
  toDirectoryResult,
  toHistoryEntry,
  toHistoryPage,
} from './lookup';

export type Commit = (patch: Partial<AppSnapshot>) => void;

const FIRST_PAGE: HistoryPageQuery = { cursor: null, search: null };

function unexpected(command: string): Error {
  return new Error(`${command} returned an unexpected payload`);
}

async function wirePage(query: HistoryPageQuery): Promise<WireHistoryPage> {
  const page = parseHistoryPage(
    await invoke<unknown>(HISTORY_PAGE_COMMAND, { cursor: query.cursor, search: query.search }),
  );
  if (page === null) {
    throw unexpected(HISTORY_PAGE_COMMAND);
  }
  return page;
}

export class Queries {
  private readonly commit: Commit;
  private load = 0;
  private rev: number | null = null;
  private seenUntilMs = 0;
  private firstPage: readonly WireHistoryEntry[] = [];

  constructor(commit: Commit) {
    this.commit = commit;
  }

  follow(history: WireHistory, snapshot: boolean): Promise<void> {
    if (history.seenUntilMs !== this.seenUntilMs) {
      this.seenUntilMs = history.seenUntilMs;
      this.commit({ newMissedCount: newMissedCount(this.firstPage, this.seenUntilMs) });
    }
    if (!snapshot && history.rev === this.rev) {
      return Promise.resolve();
    }
    this.rev = history.rev;
    return this.reload();
  }

  reset(): void {
    this.load += 1;
    this.rev = null;
  }

  async historyPage(query: HistoryPageQuery): Promise<HistoryPageResult> {
    return toHistoryPage(await wirePage(query));
  }

  async deleteHistoryEntry(id: string): Promise<void> {
    await invoke(HISTORY_DELETE_COMMAND, { id });
  }

  async clearHistory(): Promise<void> {
    await invoke(HISTORY_CLEAR_COMMAND);
  }

  async markHistorySeen(): Promise<void> {
    await invoke(HISTORY_MARK_SEEN_COMMAND);
  }

  async searchDirectory(query: DirectoryQuery): Promise<DirectorySearchResult> {
    const result = parseDirectoryResult(
      await invoke<unknown>(DIRECTORY_SEARCH_COMMAND, {
        text: query.text,
        cursor: query.cursor,
        limit: query.limit,
      }),
    );
    if (result === null) {
      throw unexpected(DIRECTORY_SEARCH_COMMAND);
    }
    return toDirectoryResult(result);
  }

  private async reload(): Promise<void> {
    const load = ++this.load;
    const page = await wirePage(FIRST_PAGE).catch((error: unknown) => {
      if (load === this.load) {
        throw error;
      }
      return null;
    });
    if (page === null || load !== this.load) {
      return;
    }
    this.firstPage = page.entries;
    this.commit({
      history: page.entries.map(toHistoryEntry),
      newMissedCount: newMissedCount(page.entries, this.seenUntilMs),
    });
  }
}

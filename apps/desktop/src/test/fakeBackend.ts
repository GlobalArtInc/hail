import { act } from 'react';
import { vi } from 'vitest';
import type { Mock } from 'vitest';
import { MockBackend } from '../backend/mock/MockBackend';
import { SIGN_IN_START, emptySnapshot } from '../backend/snapshot';
import type {
  AppSnapshot,
  BackendActions,
  DevControls,
  DirectorySearchResult,
  HailBackend,
  HistoryPageResult,
  SignInState,
  SnapshotListener,
  Unsubscribe,
} from '../backend/types';

type ActionName = keyof BackendActions;

export class FakeBackend implements HailBackend {
  readonly kind = 'tauri';
  readonly dev: DevControls | null = null;
  readonly actions: BackendActions;
  private snapshot: AppSnapshot;
  private readonly listeners = new Set<SnapshotListener>();
  private readonly calls = new Map<string, Mock>();

  constructor(snapshot: AppSnapshot) {
    this.snapshot = snapshot;
    const shape = new MockBackend('first-run').actions;
    this.actions = new Proxy(shape, {
      get: (_target, name) => (typeof name === 'string' ? this.spy(name) : undefined),
    });
  }

  call(name: ActionName): Mock {
    return this.spy(name);
  }

  show(patch: Partial<AppSnapshot>): void {
    act(() => {
      this.snapshot = { ...this.snapshot, ...patch };
      for (const listener of this.listeners) {
        listener();
      }
    });
  }

  getSnapshot(): AppSnapshot {
    return this.snapshot;
  }

  subscribe(listener: SnapshotListener): Unsubscribe {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  start(): Promise<void> {
    return Promise.resolve();
  }

  stop(): Promise<void> {
    return Promise.resolve();
  }

  historyPage(): Promise<HistoryPageResult> {
    return Promise.resolve({ entries: [], nextCursor: null });
  }

  deleteHistoryEntry(): Promise<void> {
    return Promise.resolve();
  }

  searchDirectory(): Promise<DirectorySearchResult> {
    return Promise.resolve({ status: 'superseded' });
  }

  avatarUrl(): string | null {
    return null;
  }

  private spy(name: string): Mock {
    const known = this.calls.get(name);
    if (known !== undefined) {
      return known;
    }
    const created = vi.fn();
    this.calls.set(name, created);
    return created;
  }
}

export function signInSnapshot(
  signIn: Partial<SignInState>,
  rest: Partial<AppSnapshot> = {},
): AppSnapshot {
  return { ...emptySnapshot(), ...rest, signIn: { ...SIGN_IN_START, ...signIn } };
}

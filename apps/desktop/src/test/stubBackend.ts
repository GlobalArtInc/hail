import { vi } from 'vitest';
import { MockBackend } from '../backend/mock/MockBackend';
import type {
  Account,
  AppSnapshot,
  BackendActions,
  BackendKind,
  HailBackend,
  PersonalAccountDetails,
} from '../backend/types';

export type ActionName = keyof BackendActions;

export interface StubBackend extends HailBackend {
  readonly calls: (name: ActionName) => readonly (readonly unknown[])[];
}

export function snapshotOf(overrides: Partial<AppSnapshot>): AppSnapshot {
  return { ...new MockBackend('ready').getSnapshot(), user: null, ...overrides };
}

export function manualAccount(
  id: string,
  label: string,
  details: Partial<PersonalAccountDetails> = {},
  overrides: Partial<Account> = {},
): Account {
  const manual: PersonalAccountDetails = {
    displayName: null,
    username: 'ana',
    authUser: null,
    domain: 'sip.example.org',
    port: null,
    transport: 'tls',
    encryption: 'required',
    ...details,
  };
  return {
    id,
    label,
    address: `${manual.username}@${manual.domain}`,
    authUser: manual.authUser,
    kind: 'personal',
    status: 'registered',
    registrationFailure: null,
    serverLabel: manual.domain,
    transport: manual.transport,
    encryption: manual.encryption,
    registeredSinceMs: null,
    ringEnabled: true,
    extension: null,
    proxy: null,
    manual,
    ...overrides,
  };
}

export function stubBackend(
  overrides: Partial<AppSnapshot>,
  kind: BackendKind = 'tauri',
): StubBackend {
  const snapshot = snapshotOf(overrides);
  const actions = new MockBackend('ready').actions;
  const names = Object.keys(actions) as ActionName[];
  const spies = new Map(names.map((name) => [name, vi.spyOn(actions, name)]));
  return {
    kind,
    actions,
    dev: null,
    getSnapshot: () => snapshot,
    subscribe: () => () => undefined,
    start: () => Promise.resolve(),
    stop: () => Promise.resolve(),
    historyPage: () => Promise.resolve({ entries: [], nextCursor: null }),
    deleteHistoryEntry: () => Promise.resolve(),
    searchDirectory: () => Promise.resolve({ status: 'superseded' }),
    avatarUrl: () => null,
    calls: (name) => spies.get(name)?.mock.calls ?? [],
  };
}

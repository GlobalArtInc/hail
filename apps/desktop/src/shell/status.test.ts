import { describe, expect, it } from 'vitest';
import { emptySnapshot } from '../backend/snapshot';
import type { Account, AccountStatus, AppSnapshot } from '../backend/types';
import { canPlaceCall, dotFor, pickAccount, summarize } from './status';

function account(id: string, status: AccountStatus): Account {
  return {
    id,
    label: id,
    address: `${id}@corp.example`,
    authUser: null,
    kind: 'provisioned',
    status,
    registrationFailure: null,
    serverLabel: 'corp.example',
    transport: 'tls',
    encryption: 'required',
    registeredSinceMs: null,
    ringEnabled: true,
    extension: null,
    proxy: null,
    manual: null,
  };
}

function withAccounts(...statuses: readonly AccountStatus[]): AppSnapshot {
  return {
    ...emptySnapshot(),
    accounts: statuses.map((status, index) => account(`acc-${String(index)}`, status)),
  };
}

describe('registration summary', () => {
  it('counts an account that is registering as in progress and not as registered', () => {
    expect(summarize(withAccounts('registering'))).toBe('registering');
    expect(summarize(withAccounts('registered', 'registering'))).toBe('registering');
  });

  it('does not paint a registering account green', () => {
    expect(dotFor(account('a', 'registering'))).not.toBe('success');
    expect(dotFor(account('a', 'registered'))).toBe('success');
  });

  it('keeps registered for accounts that are all registered', () => {
    expect(summarize(withAccounts('registered', 'registered'))).toBe('registered');
  });

  it('ranks a failure, an update and a missing network above a registration in progress', () => {
    expect(summarize(withAccounts('registering', 'failed'))).toBe('unregistered');
    expect(summarize(withAccounts('registering', 'needs-update'))).toBe('update');
    expect(summarize({ ...withAccounts('registering'), network: 'offline' })).toBe('offline');
  });
});

describe('account picked to call from', () => {
  const accounts = [
    account('first', 'failed'),
    account('second', 'registered'),
    account('third', 'registered'),
  ];

  it.each([
    ['the saved account when it exists', 'third', 'third'],
    ['the saved account even when it is not registered', 'first', 'first'],
    ['the first registered account when nothing is saved', null, 'second'],
    ['the first registered account when the saved one is gone', 'gone', 'second'],
  ])('is %s', (_case, preferredId, expected) => {
    expect(pickAccount(accounts, preferredId)?.id).toBe(expected);
  });

  it('falls back to the first account when none is registered', () => {
    expect(pickAccount([account('a', 'failed'), account('b', 'paused')], 'gone')?.id).toBe('a');
  });

  it('is empty without accounts', () => {
    expect(pickAccount([], 'a')).toBeUndefined();
  });
});

describe('call availability of the status dot', () => {
  it('follows the account chosen in Call from', () => {
    const snapshot = withAccounts('failed', 'registered');
    expect(canPlaceCall(snapshot, null)).toBe(true);
    expect(canPlaceCall(snapshot, 'acc-1')).toBe(true);
    expect(canPlaceCall(snapshot, 'acc-0')).toBe(false);
  });
});

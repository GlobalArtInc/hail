import { useActions, useSnapshot } from '../../backend/react';
import type { Account, AppSnapshot, Party } from '../../backend/types';
import { usePreferredAccount } from '../../preferences/react';
import { callBlock, pickAccount } from '../../shell/status';
import type { CallBlock } from '../../shell/status';

export interface CallTarget {
  block(accountId?: string): CallBlock | null;
  callable(accountId?: string): boolean;
  call(party: Party, accountId?: string): void;
}

export function callingAccount(
  snapshot: AppSnapshot,
  accountId: string | undefined,
  preferredId: string | null,
): Account | undefined {
  return accountId === undefined
    ? pickAccount(snapshot.accounts, preferredId)
    : snapshot.accounts.find((account) => account.id === accountId);
}

export function callBlockFor(
  snapshot: AppSnapshot,
  accountId: string | undefined,
  preferredId: string | null,
): CallBlock | null {
  const block = callBlock(snapshot, callingAccount(snapshot, accountId, preferredId));
  return block === 'no-account' && accountId !== undefined ? 'account-unavailable' : block;
}

export function useCallTarget(): CallTarget {
  const snapshot = useSnapshot();
  const actions = useActions();
  const preferredId = usePreferredAccount();
  const block = (accountId?: string) => callBlockFor(snapshot, accountId, preferredId);
  return {
    block,
    callable: (accountId) => block(accountId) === null,
    call: (party, accountId) => {
      const account = callingAccount(snapshot, accountId, preferredId);
      if (account !== undefined && block(accountId) === null) {
        actions.placeCall(account.id, party);
      }
    },
  };
}

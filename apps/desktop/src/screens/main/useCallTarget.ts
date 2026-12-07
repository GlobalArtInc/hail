import { useActions, useSnapshot } from '../../backend/react';
import type { Account, AppSnapshot, Party } from '../../backend/types';
import { callBlock, defaultAccount } from '../../shell/status';

export interface CallTarget {
  callable(accountId?: string): boolean;
  call(party: Party, accountId?: string): void;
}

export function callingAccount(
  snapshot: AppSnapshot,
  accountId: string | undefined,
): Account | undefined {
  const own =
    accountId === undefined
      ? undefined
      : snapshot.accounts.find(
          (account) => account.id === accountId && account.status === 'registered',
        );
  return own ?? defaultAccount(snapshot);
}

export function useCallTarget(): CallTarget {
  const snapshot = useSnapshot();
  const actions = useActions();
  const callable = (accountId?: string) =>
    callBlock(snapshot, callingAccount(snapshot, accountId)) === null;
  return {
    callable,
    call: (party, accountId) => {
      const account = callingAccount(snapshot, accountId);
      if (account !== undefined && callBlock(snapshot, account) === null) {
        actions.placeCall(account.id, party);
      }
    },
  };
}

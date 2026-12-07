import { useActions, useSnapshot } from '../../backend/react';
import type { AppSnapshot, Party } from '../../backend/types';
import { callBlock, defaultAccount } from '../../shell/status';

export interface CallTarget {
  callable(accountId?: string): boolean;
  call(party: Party, accountId?: string): void;
}

function callingAccountId(
  snapshot: AppSnapshot,
  accountId: string | undefined,
): string | undefined {
  return accountId ?? defaultAccount(snapshot)?.id;
}

export function useCallTarget(): CallTarget {
  const snapshot = useSnapshot();
  const actions = useActions();
  const callable = () => callBlock(snapshot, defaultAccount(snapshot)) === null;
  return {
    callable,
    call: (party, accountId) => {
      const chosen = callingAccountId(snapshot, accountId);
      if (chosen !== undefined && callable()) {
        actions.placeCall(chosen, party);
      }
    },
  };
}

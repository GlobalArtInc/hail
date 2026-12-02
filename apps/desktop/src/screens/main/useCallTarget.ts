import { useActions, useSnapshot } from '../../backend/react';
import type { Party } from '../../backend/types';
import { callBlock, defaultAccount } from '../../shell/status';

export interface CallTarget {
  readonly callable: boolean;
  call(party: Party): void;
}

export function useCallTarget(): CallTarget {
  const snapshot = useSnapshot();
  const actions = useActions();
  const account = defaultAccount(snapshot);
  const callable = callBlock(snapshot, account) === null;
  return {
    callable,
    call: (party) => {
      if (callable && account !== undefined) {
        actions.placeCall(account.id, party);
      }
    },
  };
}

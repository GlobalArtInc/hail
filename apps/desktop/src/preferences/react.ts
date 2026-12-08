import { useSyncExternalStore } from 'react';
import { getPreferredAccountId, subscribePreferredAccount } from './callFrom';

export function usePreferredAccount(): string | null {
  return useSyncExternalStore(subscribePreferredAccount, getPreferredAccountId);
}

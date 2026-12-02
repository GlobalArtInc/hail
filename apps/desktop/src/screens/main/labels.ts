import type { HistoryEntry } from '../../backend/types';
import type { TranslationKey } from '../../i18n';
import type { CallBlock } from '../../shell/status';

export function directionKey(entry: HistoryEntry): TranslationKey {
  if (entry.outcome === 'missed') {
    return 'app.recents.missed';
  }
  if (entry.outcome === 'no-answer') {
    return 'app.recents.no_answer';
  }
  return entry.direction === 'incoming' ? 'app.recents.incoming' : 'app.recents.outgoing';
}

export const CALL_BLOCK_KEYS: Readonly<Record<CallBlock, TranslationKey>> = {
  offline: 'app.offline.title',
  'no-account': 'app.noaccounts.title',
  'account-unavailable': 'app.keypad.reason.account_unavailable',
};

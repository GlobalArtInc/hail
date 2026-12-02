import type { HistoryEntry } from '../../backend/types';
import type { TranslationKey } from '../../i18n';

export function directionKey(entry: HistoryEntry): TranslationKey {
  if (entry.outcome === 'missed') {
    return 'app.recents.missed';
  }
  if (entry.outcome === 'no-answer') {
    return 'app.recents.no_answer';
  }
  return entry.direction === 'incoming' ? 'app.recents.incoming' : 'app.recents.outgoing';
}

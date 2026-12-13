import type { Contact, HistoryEntry, Party } from '../../backend/types';
import { displayNumber, partyTitle } from '../../backend/party';
import { Highlight, Icon, IconButton, ListRow } from '../../design';
import { formatClock } from '../../i18n';
import type { Locale } from '../../i18n';
import { useT } from '../../i18n/react';
import { directionKey } from './labels';

const MAX_RECENT = 3;

export interface Suggestion {
  readonly id: string;
  readonly party: Party;
  readonly contact: Contact | null;
  readonly entry: HistoryEntry | null;
}

export function uniqueRecent(history: readonly HistoryEntry[]): readonly HistoryEntry[] {
  const seen = new Set<string>();
  const result: HistoryEntry[] = [];
  for (const entry of history) {
    const shown = displayNumber(entry.party.number);
    if (!seen.has(shown)) {
      seen.add(shown);
      result.push(entry);
    }
  }
  return result.slice(0, MAX_RECENT);
}

interface SuggestionRowProps {
  readonly suggestion: Suggestion;
  readonly query: string;
  readonly selected: boolean;
  readonly callable: boolean;
  readonly locale: Locale;
  readonly onSelect: () => void;
  readonly onCall: () => void;
}

export function SuggestionRow({
  suggestion,
  query,
  selected,
  callable,
  locale,
  onSelect,
  onCall,
}: SuggestionRowProps) {
  const t = useT();
  const { party, contact, entry } = suggestion;
  const number = displayNumber(party.number);
  const name = party.name ?? number;
  const subtitle =
    contact !== null ? (
      <>
        {contact.extension === null ? null : (
          <Highlight text={t('app.directory.ext', { ext: contact.extension })} query={query} />
        )}
        {' · '}
        {contact.shared ? t('app.directory.source.shared') : (contact.department ?? '')}
      </>
    ) : entry === null ? null : (
      <>
        {t(directionKey(entry))} {'·'} {formatClock(entry.startedAtMs, locale)}
      </>
    );
  return (
    <ListRow
      id={suggestion.id}
      selected={selected}
      avatar={party.name}
      title={contact === null ? name : <Highlight text={name} query={query} />}
      subtitle={subtitle}
      hint={partyTitle(party)}
      tail={contact?.favourite === true ? <Icon name="star-filled" size="sm" /> : undefined}
      onSelect={onSelect}
      action={
        <IconButton
          icon="phone"
          size="sm"
          variant="success"
          disabled={!callable}
          label={
            party.name === null
              ? t('app.call_number', { number })
              : t('app.call_person', { name: party.name })
          }
          onClick={onCall}
        />
      }
    />
  );
}

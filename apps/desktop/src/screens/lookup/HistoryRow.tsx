import type { HistoryEntry } from '../../backend/types';
import { displayNumber, partyTitle } from '../../backend/party';
import { Icon, IconButton } from '../../design';
import { formatClock, formatDuration } from '../../i18n';
import type { TranslationKey } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';

interface HistoryRowProps {
  readonly entry: HistoryEntry;
  readonly accountLabel: string;
  readonly callable: boolean;
  readonly unavailable: boolean;
  readonly onCall: () => void;
  readonly onRemove: () => void;
}

function kindKey(entry: HistoryEntry): TranslationKey {
  switch (entry.outcome) {
    case 'missed':
      return 'app.recents.missed';
    case 'rejected':
      return 'app.recents.declined';
    case 'no-answer':
      return 'app.recents.no_answer';
    case 'answered':
      return entry.direction === 'incoming' ? 'app.recents.incoming' : 'app.recents.outgoing';
  }
}

export function HistoryRow({
  entry,
  accountLabel,
  callable,
  unavailable,
  onCall,
  onRemove,
}: HistoryRowProps) {
  const t = useT();
  const locale = useLocale();
  const number = displayNumber(entry.party.number);
  const name = entry.party.name ?? number;
  const where =
    entry.party.extension === null
      ? entry.party.name === null
        ? null
        : number
      : t('app.directory.ext', { ext: entry.party.extension });
  const kind = t(kindKey(entry));
  const outcome =
    entry.outcome === 'answered' ? formatDuration(entry.durationSeconds, locale) : kind;
  return (
    <li className={`rec${entry.outcome === 'missed' ? ' missed' : ''}`}>
      <span className="dir">
        <Icon
          name={entry.direction === 'incoming' ? 'arrow-down-left' : 'arrow-up-right'}
          size="sm"
        />
        <span className="visually-hidden">{kind}</span>
      </span>
      <div title={partyTitle(entry.party)}>
        <strong>{name}</strong>
        <span>{[where ?? '', accountLabel].filter((part) => part !== '').join(' · ')}</span>
        {unavailable ? <span>{t('app.keypad.reason.account_unavailable')}</span> : null}
      </div>
      <span className="when">
        {formatClock(entry.startedAtMs, locale)}
        <br />
        {outcome}
      </span>
      <div className="row row-tight">
        <IconButton
          icon="phone"
          size="sm"
          disabled={!callable}
          label={
            entry.party.name === null
              ? t('app.call_number', { number })
              : t('app.call_person', { name: entry.party.name })
          }
          onClick={onCall}
        />
        <IconButton
          icon="x"
          size="sm"
          label={t('app.recents.delete', { name })}
          onClick={onRemove}
        />
      </div>
    </li>
  );
}

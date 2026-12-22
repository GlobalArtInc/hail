import { useAvatarUrl } from '../../backend/react';
import type { DirectoryEntry, Party } from '../../backend/types';
import { Highlight, IconButton, ListRow } from '../../design';
import { useT } from '../../i18n/react';

interface DirectoryRowProps {
  readonly entry: DirectoryEntry;
  readonly query: string;
  readonly selected: boolean;
  readonly party: Party | null;
  readonly callable: boolean;
  readonly onSelect: () => void;
  readonly onCall: (party: Party) => void;
}

function subtitleOf(entry: DirectoryEntry, ext: (value: string) => string): string {
  const parts = [
    entry.department,
    entry.extensions[0] === undefined ? null : ext(entry.extensions[0]),
  ];
  return parts.filter((part): part is string => part !== null).join(' · ');
}

export function DirectoryRow({
  entry,
  query,
  selected,
  party,
  callable,
  onSelect,
  onCall,
}: DirectoryRowProps) {
  const t = useT();
  const avatarUrl = useAvatarUrl(entry.id, entry.avatar);
  return (
    <ListRow
      id={`dir-${entry.id}`}
      selected={selected}
      avatar={entry.name}
      avatarSrc={avatarUrl}
      title={<Highlight text={entry.name} query={query} />}
      subtitle={subtitleOf(entry, (ext) => t('app.directory.ext', { ext }))}
      onSelect={onSelect}
      action={
        party === null ? undefined : (
          <IconButton
            icon="phone"
            size="sm"
            variant="success"
            disabled={!callable}
            label={t('app.call_person', { name: entry.name })}
            onClick={() => {
              onCall(party);
            }}
          />
        )
      }
    />
  );
}

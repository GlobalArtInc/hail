import { useAvatarUrl } from '../../backend/react';
import { Avatar, IconButton } from '../../design';
import type { DirectoryEntry, Party } from '../../backend/types';
import { useT } from '../../i18n/react';
import { sourceHost } from './query';

interface DirectoryDetailProps {
  readonly entry: DirectoryEntry;
  readonly callable: boolean;
  readonly onCall: (party: Party) => void;
}

export function DirectoryDetail({ entry, callable, onCall }: DirectoryDetailProps) {
  const t = useT();
  const host = sourceHost(entry.source);
  const avatarUrl = useAvatarUrl(entry.id, entry.avatar);
  return (
    <aside className="dir-detail" aria-label={t('app.directory.details')}>
      <Avatar name={entry.name} size="xl" src={avatarUrl} />
      <h2>{entry.name}</h2>
      <p className="muted">{entry.department ?? ''}</p>
      <ul className="dir-numbers">
        {entry.extensions.map((extension) => (
          <li key={extension}>
            <div>
              <span>{t('app.directory.extension')}</span>
              <strong>{extension}</strong>
            </div>
            <IconButton
              icon="phone"
              size="sm"
              variant="success"
              disabled={!callable}
              label={t('app.call_number', { number: extension })}
              onClick={() => {
                onCall({ name: entry.name, number: extension, extension });
              }}
            />
          </li>
        ))}
        {entry.email === null ? null : (
          <li>
            <div>
              <span>{t('app.directory.email')}</span>
              <strong className="email">{entry.email}</strong>
            </div>
          </li>
        )}
        {host === null ? null : (
          <li>
            <div>
              <span>{t('app.directory.source.label')}</span>
              <strong>{host}</strong>
            </div>
          </li>
        )}
      </ul>
    </aside>
  );
}

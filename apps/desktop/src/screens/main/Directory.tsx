import { useEffect, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { useBackend, useSnapshot } from '../../backend/react';
import type { DirectoryEntry, Party } from '../../backend/types';
import {
  Button,
  EmptyState,
  Highlight,
  IconButton,
  ListRow,
  SearchField,
  SkeletonList,
} from '../../design';
import { useT } from '../../i18n/react';
import { MainFrame } from '../../shell/MainFrame';
import { DirectoryDetail } from '../lookup/DirectoryDetail';
import { DirectoryProblemView } from '../lookup/DirectoryProblemView';
import {
  MAX_QUERY_CHARS,
  MIN_DIRECTORY_QUERY_CHARS,
  QUERY_DEBOUNCE_MS,
  directoryQueryReady,
  normaliseQuery,
} from '../lookup/query';
import { useDebounced } from '../lookup/useDebounced';
import { useDirectorySearch } from '../lookup/useDirectorySearch';
import { useCallTarget } from './useCallTarget';

function partyOf(entry: DirectoryEntry): Party | null {
  const extension = entry.extensions[0];
  return extension === undefined ? null : { name: entry.name, number: extension, extension };
}

function subtitleOf(entry: DirectoryEntry, ext: (value: string) => string): string {
  const parts = [
    entry.department,
    entry.extensions[0] === undefined ? null : ext(entry.extensions[0]),
  ];
  return parts.filter((part): part is string => part !== null).join(' · ');
}

export function Directory() {
  const t = useT();
  const backend = useBackend();
  const snapshot = useSnapshot();
  const target = useCallTarget();
  const [typed, setTyped] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const query = normaliseQuery(useDebounced(typed, QUERY_DEBOUNCE_MS));
  const ready = directoryQueryReady(query);
  const online = snapshot.network === 'online';
  const { view, retry, more } = useDirectorySearch(backend, ready ? query : null, online);

  const entries = view.entries;
  const selected = entries.find((entry) => entry.id === selectedId) ?? entries[0] ?? null;
  const selectedKey = selected === null ? null : selected.id;
  useEffect(() => {
    if (selectedKey !== null) {
      document.getElementById(`dir-${selectedKey}`)?.scrollIntoView({ block: 'nearest' });
    }
  }, [selectedKey]);

  const search = (
    <SearchField
      compact
      label={t('app.directory.search')}
      value={typed}
      maxLength={MAX_QUERY_CHARS}
      autoComplete="off"
      spellCheck={false}
      onChange={(event) => {
        setTyped(event.target.value);
      }}
    />
  );

  const moveSelection = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = selected === null ? -1 : entries.findIndex((entry) => entry.id === selected.id);
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setSelectedId(entries[Math.min(entries.length - 1, index + 1)]?.id ?? null);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setSelectedId(entries[Math.max(0, index - 1)]?.id ?? null);
    } else if (event.key === 'Home') {
      event.preventDefault();
      setSelectedId(entries[0]?.id ?? null);
    } else if (event.key === 'End') {
      event.preventDefault();
      setSelectedId(entries[entries.length - 1]?.id ?? null);
    } else if (event.key === 'Enter' && selected !== null) {
      event.preventDefault();
      const party = partyOf(selected);
      if (party !== null) {
        target.call(party);
      }
    }
  };

  let content;
  if (!online) {
    content = (
      <EmptyState
        icon="wifi-off"
        title={t('app.directory.offline.title')}
        body={t('app.directory.offline.body')}
      />
    );
  } else if (!ready) {
    content = (
      <EmptyState
        icon="search"
        title={t('app.directory.hint.title')}
        body={t('app.directory.hint.body', { count: MIN_DIRECTORY_QUERY_CHARS })}
      />
    );
  } else if (view.problem !== null && entries.length === 0) {
    content = <DirectoryProblemView key={view.problem.id} problem={view.problem} onRetry={retry} />;
  } else if (view.loading && entries.length === 0) {
    content = <SkeletonList label={t('app.directory.loading')} />;
  } else if (entries.length === 0) {
    content = (
      <EmptyState
        icon="search"
        title={t('app.directory.noresults.title', { query })}
        body={t('app.directory.noresults.body')}
      />
    );
  } else {
    content = (
      <div className="dir-split">
        <div className="dir-results">
          <p className="visually-hidden" aria-live="polite">
            {t('app.directory.count', { count: entries.length })}
          </p>
          <div
            className="dir-list"
            role="listbox"
            tabIndex={0}
            aria-label={t('app.nav.directory')}
            aria-activedescendant={selected === null ? undefined : `dir-${selected.id}`}
            onKeyDown={moveSelection}
          >
            {entries.map((entry) => {
              const party = partyOf(entry);
              return (
                <ListRow
                  key={entry.id}
                  id={`dir-${entry.id}`}
                  selected={entry.id === selected?.id}
                  avatar={entry.name}
                  title={<Highlight text={entry.name} query={query} />}
                  subtitle={subtitleOf(entry, (ext) => t('app.directory.ext', { ext }))}
                  onSelect={() => {
                    setSelectedId(entry.id);
                  }}
                  action={
                    party === null ? undefined : (
                      <IconButton
                        icon="phone"
                        size="sm"
                        variant="success"
                        disabled={!target.callable()}
                        label={t('app.call_person', { name: entry.name })}
                        onClick={() => {
                          target.call(party);
                        }}
                      />
                    )
                  }
                />
              );
            })}
          </div>
          {view.problem === null ? null : (
            <DirectoryProblemView
              key={view.problem.id}
              problem={view.problem}
              onRetry={retry}
              inline
            />
          )}
          {view.nextCursor === null || view.problem !== null ? null : (
            <div className="dir-more">
              <Button size="sm" busy={view.loading} onClick={more}>
                {t('app.directory.more')}
              </Button>
            </div>
          )}
        </div>
        {selected === null ? null : (
          <DirectoryDetail
            entry={selected}
            callable={target.callable()}
            onCall={(party) => {
              target.call(party);
            }}
          />
        )}
      </div>
    );
  }

  return (
    <MainFrame route="directory" title={t('app.nav.directory')} toolbar={search}>
      {content}
    </MainFrame>
  );
}

import { useEffect, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import { matchesQuery, partyFromContact } from '../../backend/party';
import type { Contact } from '../../backend/types';
import {
  Avatar,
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
import { useCallTarget } from './useCallTarget';

interface LetterGroup {
  readonly letter: string;
  readonly contacts: readonly Contact[];
}

function groupByLetter(contacts: readonly Contact[]): readonly LetterGroup[] {
  const sorted = [...contacts].sort((left, right) => left.name.localeCompare(right.name));
  const groups: LetterGroup[] = [];
  for (const contact of sorted) {
    const letter = contact.name.charAt(0).toLocaleUpperCase();
    const last = groups[groups.length - 1];
    if (last?.letter === letter) {
      groups[groups.length - 1] = { letter, contacts: [...last.contacts, contact] };
    } else {
      groups.push({ letter, contacts: [contact] });
    }
  }
  return groups;
}

export function Directory() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const target = useCallTarget();
  const [query, setQuery] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const search = (
    <SearchField
      compact
      label={t('app.directory.search')}
      value={query}
      onChange={(event) => {
        setQuery(event.target.value);
      }}
    />
  );
  const results = snapshot.contacts.filter((contact) => matchesQuery(contact, query));
  const flat = groupByLetter(results).flatMap((group) => group.contacts);
  const selected = flat.find((contact) => contact.id === selectedId) ?? flat[0] ?? null;

  const selectedKey = selected === null ? null : selected.id;
  useEffect(() => {
    if (selectedKey !== null) {
      document.getElementById(`dir-${selectedKey}`)?.scrollIntoView({ block: 'nearest' });
    }
  }, [selectedKey]);

  const moveSelection = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = selected === null ? -1 : flat.findIndex((contact) => contact.id === selected.id);
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setSelectedId(flat[Math.min(flat.length - 1, index + 1)]?.id ?? null);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setSelectedId(flat[Math.max(0, index - 1)]?.id ?? null);
    } else if (event.key === 'Home') {
      event.preventDefault();
      setSelectedId(flat[0]?.id ?? null);
    } else if (event.key === 'End') {
      event.preventDefault();
      setSelectedId(flat[flat.length - 1]?.id ?? null);
    } else if (event.key === 'Enter' && selected !== null) {
      event.preventDefault();
      target.call(partyFromContact(selected));
    }
  };

  let content;
  if (snapshot.network === 'offline') {
    content = (
      <EmptyState
        icon="wifi-off"
        title={t('app.directory.offline.title')}
        body={t('app.directory.offline.body')}
      />
    );
  } else if (snapshot.directoryStatus === 'error') {
    content = (
      <EmptyState
        error
        icon="circle-alert"
        title={t('app.directory.error.title')}
        body={t('app.directory.error.body')}
        actions={
          <Button
            variant="primary"
            onClick={() => {
              actions.retryDirectory();
            }}
          >
            {t('app.retry')}
          </Button>
        }
      />
    );
  } else if (snapshot.directoryStatus === 'loading') {
    content = <SkeletonList label={t('app.directory.loading')} />;
  } else if (results.length === 0) {
    content = (
      <EmptyState
        icon="search"
        title={t('app.directory.noresults.title', { query: query.trim() })}
        body={t('app.directory.noresults.body')}
      />
    );
  } else {
    content = (
      <div className="dir-split">
        <div
          className="dir-list"
          role="listbox"
          tabIndex={0}
          aria-label={t('app.nav.directory')}
          aria-activedescendant={selected === null ? undefined : `dir-${selected.id}`}
          onKeyDown={moveSelection}
        >
          {groupByLetter(results).map((group) => (
            <div key={group.letter}>
              <p className="letter" aria-hidden="true">
                {group.letter}
              </p>
              {group.contacts.map((contact) => (
                <ListRow
                  key={contact.id}
                  id={`dir-${contact.id}`}
                  selected={contact.id === selected?.id}
                  avatar={contact.name}
                  title={<Highlight text={contact.name} query={query} />}
                  subtitle={contactSubtitle(contact, t)}
                  onSelect={() => {
                    setSelectedId(contact.id);
                  }}
                  action={
                    <IconButton
                      icon="phone"
                      size="sm"
                      variant="success"
                      disabled={!target.callable}
                      label={t('app.call_person', { name: contact.name })}
                      onClick={() => {
                        target.call(partyFromContact(contact));
                      }}
                    />
                  }
                />
              ))}
            </div>
          ))}
        </div>
        {selected === null ? null : <ContactDetail contact={selected} callable={target.callable} />}
      </div>
    );
  }

  return (
    <MainFrame route="directory" title={t('app.nav.directory')} toolbar={search}>
      {content}
    </MainFrame>
  );
}

function contactSubtitle(contact: Contact, t: ReturnType<typeof useT>): string {
  const parts = [
    contact.shared ? t('app.directory.source.shared') : contact.department,
    contact.extension === null ? null : t('app.directory.ext', { ext: contact.extension }),
  ].filter((part): part is string => part !== null);
  return parts.join(' · ');
}

interface ContactDetailProps {
  readonly contact: Contact;
  readonly callable: boolean;
}

function ContactDetail({ contact, callable }: ContactDetailProps) {
  const t = useT();
  const actions = useActions();
  const target = useCallTarget();
  const role =
    contact.department !== null && contact.title !== null
      ? t('app.directory.role', { department: contact.department, title: contact.title })
      : contact.shared
        ? t('app.directory.source.shared')
        : (contact.department ?? '');
  return (
    <aside className="dir-detail" aria-label={t('app.directory.details')}>
      <Avatar name={contact.name} size="xl" />
      <h2>{contact.name}</h2>
      <p className="muted">{role}</p>
      <div className="row">
        <Button
          size="sm"
          icon={contact.favourite ? 'star-filled' : 'star'}
          aria-pressed={contact.favourite}
          onClick={() => {
            actions.toggleFavourite(contact.id);
          }}
        >
          {t('app.directory.favourite')}
        </Button>
      </div>
      <ul className="dir-numbers">
        {contact.extension === null ? null : (
          <NumberRow
            label={t('app.directory.extension')}
            value={contact.extension}
            callable={callable}
            onCall={() => {
              target.call({
                name: contact.name,
                number: contact.extension ?? '',
                extension: contact.extension,
              });
            }}
          />
        )}
        {contact.mobile === null ? null : (
          <NumberRow
            label={t('app.directory.mobile')}
            value={contact.mobile}
            callable={callable}
            onCall={() => {
              target.call({ name: contact.name, number: contact.mobile ?? '', extension: null });
            }}
          />
        )}
        {contact.email === null ? null : (
          <li>
            <div>
              <span>{t('app.directory.email')}</span>
              <strong className="email">{contact.email}</strong>
            </div>
          </li>
        )}
      </ul>
    </aside>
  );
}

interface NumberRowProps {
  readonly label: string;
  readonly value: string;
  readonly callable: boolean;
  readonly onCall: () => void;
}

function NumberRow({ label, value, callable, onCall }: NumberRowProps) {
  const t = useT();
  return (
    <li>
      <div>
        <span>{label}</span>
        <strong>{value}</strong>
      </div>
      <IconButton
        icon="phone"
        size="sm"
        variant="success"
        disabled={!callable}
        label={t('app.call_number', { number: value })}
        onClick={onCall}
      />
    </li>
  );
}

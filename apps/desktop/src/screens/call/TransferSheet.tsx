import { useId, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import { matchesQuery, partyFromContact } from '../../backend/party';
import type { Call } from '../../backend/types';
import { Button, Highlight, ListRow, SearchField, Sheet } from '../../design';
import { useT } from '../../i18n/react';

interface TransferSheetProps {
  readonly call: Call;
  readonly onClose: () => void;
}

const MAX_RESULTS = 6;

export function TransferSheet({ call, onClose }: TransferSheetProps) {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const listId = useId();
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const matches = snapshot.contacts
    .filter((contact) => contact.extension !== null || contact.mobile !== null)
    .filter((contact) => matchesQuery(contact, query))
    .slice(0, MAX_RESULTS);
  const index = Math.min(selectedIndex, matches.length - 1);
  const chosen = matches[index];
  const optionId = (contactId: string) => `${listId}-${contactId}`;

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setSelectedIndex(Math.min(matches.length - 1, index + 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setSelectedIndex(Math.max(0, index - 1));
    }
  };

  const talkFirst = () => {
    if (chosen !== undefined) {
      actions.transferTalkFirst(call.id, partyFromContact(chosen));
      onClose();
    }
  };

  return (
    <Sheet
      title={t('app.transfer.title', { name: call.party.name ?? call.party.number })}
      description={t('app.transfer.subtitle')}
      onClose={onClose}
      onSubmit={talkFirst}
      footer={
        <>
          <Button onClick={onClose}>{t('app.cancel')}</Button>
          <Button
            title={t('app.transfer.now.hint')}
            disabled={chosen === undefined}
            onClick={() => {
              if (chosen !== undefined) {
                actions.transferNow(call.id, partyFromContact(chosen));
                onClose();
              }
            }}
          >
            {t('app.transfer.now')}
          </Button>
          <Button variant="primary" icon="phone" type="submit" disabled={chosen === undefined}>
            {t('app.transfer.talk_first')}
          </Button>
        </>
      }
    >
      <SearchField
        label={t('app.transfer.search')}
        role="combobox"
        aria-autocomplete="list"
        aria-controls={listId}
        aria-expanded={matches.length > 0}
        aria-activedescendant={chosen === undefined ? undefined : optionId(chosen.id)}
        value={query}
        data-autofocus
        autoComplete="off"
        onChange={(event) => {
          setQuery(event.target.value);
          setSelectedIndex(0);
        }}
        onKeyDown={onKeyDown}
      />
      <div id={listId} role="listbox" aria-label={t('app.keypad.matches')}>
        {matches.map((contact, position) => (
          <ListRow
            key={contact.id}
            id={optionId(contact.id)}
            selected={position === index}
            avatar={contact.name}
            title={<Highlight text={contact.name} query={query} />}
            subtitle={[
              contact.extension === null
                ? contact.mobile
                : t('app.directory.ext', { ext: contact.extension }),
              contact.shared ? t('app.directory.source.shared') : contact.department,
            ]
              .filter((part): part is string => part !== null)
              .join(' · ')}
            onSelect={() => {
              setSelectedIndex(position);
            }}
          />
        ))}
      </div>
    </Sheet>
  );
}

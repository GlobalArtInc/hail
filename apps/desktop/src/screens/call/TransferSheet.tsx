import { useEffect, useId, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import { matchesQuery, partyFromContact, partyFromNumber } from '../../backend/party';
import type { Call, Contact, Party } from '../../backend/types';
import { Button, Highlight, Icon, ListRow, SearchField, Sheet } from '../../design';
import { useT } from '../../i18n/react';
import { useActionGuard } from '../useActionGuard';
import { partyName } from './callText';

interface TransferSheetProps {
  readonly call: Call;
  readonly onClose: () => void;
}

interface TransferOption {
  readonly id: string;
  readonly party: Party;
  readonly contact: Contact | null;
}

const MAX_RESULTS = 6;
const TYPED_ID = 'typed';

export function TransferSheet({ call, onClose }: TransferSheetProps) {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const listId = useId();
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const signature = `${call.transfer.kind}:${snapshot.transfer?.consultCallId ?? ''}`;
  const [openedSignature] = useState(signature);
  const [openedError] = useState(snapshot.error);
  const guard = useActionGuard(signature);
  const typed = query.trim();
  const options: readonly TransferOption[] = [
    ...snapshot.contacts
      .filter((contact) => contact.extension !== null || contact.mobile !== null)
      .filter((contact) => matchesQuery(contact, query))
      .slice(0, MAX_RESULTS)
      .map((contact) => ({ id: contact.id, party: partyFromContact(contact), contact })),
    ...(typed === '' ? [] : [{ id: TYPED_ID, party: partyFromNumber(typed), contact: null }]),
  ];
  const index = Math.min(selectedIndex, options.length - 1);
  const chosen = options[index];
  const optionId = (id: string) => `${listId}-${id}`;
  const error = snapshot.error;
  const invalid = error?.code === 'invalid-target' && error !== openedError;
  const failed = error !== null && error !== openedError && error.code !== 'invalid-target';

  useEffect(() => {
    if (signature !== openedSignature || failed) {
      onClose();
    }
  }, [signature, openedSignature, failed, onClose]);

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setSelectedIndex(Math.min(options.length - 1, index + 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setSelectedIndex(Math.max(0, index - 1));
    }
  };

  const talkFirst = () => {
    if (chosen !== undefined) {
      guard.run(() => {
        actions.transferTalkFirst(call.id, chosen.party);
      });
    }
  };

  const transferNow = () => {
    if (chosen !== undefined) {
      guard.run(() => {
        actions.transferNow(call.id, chosen.party);
      });
    }
  };

  return (
    <Sheet
      title={t('app.transfer.title', { name: partyName(call.party) })}
      description={t('app.transfer.subtitle')}
      onClose={onClose}
      onSubmit={talkFirst}
      footer={
        <>
          <Button onClick={onClose}>{t('app.cancel')}</Button>
          <Button
            title={t('app.transfer.now.hint')}
            disabled={chosen === undefined || guard.busy}
            onClick={transferNow}
          >
            {t('app.transfer.now')}
          </Button>
          <Button
            variant="primary"
            icon="phone"
            type="submit"
            disabled={chosen === undefined || guard.busy}
          >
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
        aria-expanded={options.length > 0}
        aria-activedescendant={chosen === undefined ? undefined : optionId(chosen.id)}
        aria-invalid={invalid ? true : undefined}
        aria-describedby={invalid ? `${listId}-invalid` : undefined}
        value={query}
        data-autofocus
        autoComplete="off"
        onChange={(event) => {
          setQuery(event.target.value);
          setSelectedIndex(0);
          if (invalid) {
            actions.dismissError();
          }
        }}
        onKeyDown={onKeyDown}
      />
      {invalid ? (
        <p className="error-text" id={`${listId}-invalid`} role="alert">
          <Icon name="circle-alert" size="sm" />
          {t('error.invalid_target.body')}
        </p>
      ) : null}
      <div id={listId} role="listbox" aria-label={t('app.keypad.matches')}>
        {options.map((option, position) => (
          <ListRow
            key={option.id}
            id={optionId(option.id)}
            selected={position === index}
            avatar={option.contact?.name ?? null}
            title={
              option.contact === null ? (
                t('app.transfer.use_typed', { number: typed })
              ) : (
                <Highlight text={option.contact.name} query={query} />
              )
            }
            subtitle={
              option.contact === null
                ? t('app.transfer.use_typed.hint')
                : [
                    option.contact.extension === null
                      ? option.contact.mobile
                      : t('app.directory.ext', { ext: option.contact.extension }),
                    option.contact.shared
                      ? t('app.directory.source.shared')
                      : option.contact.department,
                  ]
                    .filter((part): part is string => part !== null)
                    .join(' · ')
            }
            onSelect={() => {
              setSelectedIndex(position);
            }}
          />
        ))}
      </div>
    </Sheet>
  );
}

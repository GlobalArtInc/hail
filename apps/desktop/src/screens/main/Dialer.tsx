import { useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import { matchesQuery, partyFromContact, partyFromNumber } from '../../backend/party';
import type { Contact, HistoryEntry, Party } from '../../backend/types';
import {
  EmptyState,
  Highlight,
  Icon,
  IconButton,
  KeypadKey,
  ListRow,
  Select,
  StatusDot,
} from '../../design';
import { formatClock } from '../../i18n';
import type { Locale } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';
import { MainFrame } from '../../shell/MainFrame';
import { hrefFor } from '../../router/route';
import { callBlock, dotFor } from '../../shell/status';
import { CALL_BLOCK_KEYS, directionKey } from './labels';

interface KeypadSpec {
  readonly digit: string;
  readonly letters: string;
}

const KEYS: readonly KeypadSpec[] = [
  { digit: '1', letters: '' },
  { digit: '2', letters: 'ABC' },
  { digit: '3', letters: 'DEF' },
  { digit: '4', letters: 'GHI' },
  { digit: '5', letters: 'JKL' },
  { digit: '6', letters: 'MNO' },
  { digit: '7', letters: 'PQRS' },
  { digit: '8', letters: 'TUV' },
  { digit: '9', letters: 'WXYZ' },
  { digit: '*', letters: '' },
  { digit: '0', letters: '+' },
  { digit: '#', letters: '' },
];

const MAX_MATCHES = 5;
const MAX_RECENT = 3;

interface Suggestion {
  readonly id: string;
  readonly party: Party;
  readonly contact: Contact | null;
  readonly entry: HistoryEntry | null;
}

function uniqueRecent(history: readonly HistoryEntry[]): readonly HistoryEntry[] {
  const seen = new Set<string>();
  const result: HistoryEntry[] = [];
  for (const entry of history) {
    if (!seen.has(entry.party.number)) {
      seen.add(entry.party.number);
      result.push(entry);
    }
  }
  return result.slice(0, MAX_RECENT);
}

export function Dialer() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const [number, setNumber] = useState('');
  const [chosenAccount, setChosenAccount] = useState<string | null>(null);
  const [selected, setSelected] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);
  const query = number.trim();
  const accountId =
    snapshot.accounts.find((account) => account.id === chosenAccount)?.id ??
    snapshot.accounts.find((account) => account.status === 'registered')?.id ??
    snapshot.accounts[0]?.id ??
    '';
  const account = snapshot.accounts.find((entry) => entry.id === accountId);
  const block = callBlock(snapshot, account);
  const callable = block === null;

  const suggestions = useMemo<readonly Suggestion[]>(() => {
    if (query === '') {
      return uniqueRecent(snapshot.history).map((entry) => ({
        id: `recent-${entry.id}`,
        party: entry.party,
        contact: null,
        entry,
      }));
    }
    return snapshot.contacts
      .filter((contact) => matchesQuery(contact, query))
      .slice(0, MAX_MATCHES)
      .map((contact) => ({
        id: `match-${contact.id}`,
        party: partyFromContact(contact),
        contact,
        entry: null,
      }));
  }, [query, snapshot.contacts, snapshot.history]);

  const activeIndex = query === '' ? -1 : Math.min(selected, suggestions.length - 1);
  const activeId = suggestions[activeIndex]?.id;

  const callParty = (party: Party) => {
    if (callable && accountId !== '') {
      actions.placeCall(accountId, party);
    }
  };

  const callNumber = () => {
    const active = suggestions[activeIndex];
    if (active !== undefined) {
      callParty(active.party);
    } else if (query !== '') {
      callParty(partyFromNumber(query));
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      callNumber();
    } else if (event.key === 'ArrowDown' && suggestions.length > 0) {
      event.preventDefault();
      setSelected(Math.min(suggestions.length - 1, activeIndex + 1));
    } else if (event.key === 'ArrowUp' && suggestions.length > 0) {
      event.preventDefault();
      setSelected(Math.max(0, activeIndex - 1));
    }
  };

  const accountOptions = snapshot.accounts.map((entry) => ({
    value: entry.id,
    label: entry.extension === null ? entry.label : `${entry.label} · ${entry.extension}`,
  }));

  if (snapshot.accounts.length === 0) {
    return (
      <MainFrame route="keypad" title={t('app.nav.keypad')}>
        <EmptyState
          icon="contact"
          title={t('app.noaccounts.title')}
          body={t('app.noaccounts.body', {
            org: snapshot.user?.organisation ?? t('app.noaccounts.org_fallback'),
          })}
          actions={
            <a className="btn btn-primary" href={hrefFor('settings-accounts')}>
              {t('app.noaccounts.add')}
            </a>
          }
        />
      </MainFrame>
    );
  }

  return (
    <MainFrame route="keypad" title={t('app.nav.keypad')}>
      <div className="dial">
        <div className="dial-left">
          <div className="dial-from">
            <label htmlFor="dial-from">{t('app.keypad.call_from')}</label>
            <Select
              id="dial-from"
              value={accountId}
              options={accountOptions}
              leading={account === undefined ? undefined : <StatusDot tone={dotFor(account)} />}
              onChange={setChosenAccount}
            />
          </div>
          <div className="dial-number">
            <input
              type="text"
              inputMode="tel"
              role="combobox"
              aria-label={t('app.keypad.number')}
              aria-autocomplete="list"
              aria-expanded={suggestions.length > 0}
              aria-controls="dial-suggestions"
              aria-activedescendant={activeId}
              placeholder={t('app.keypad.placeholder')}
              value={number}
              ref={inputRef}
              onChange={(event) => {
                setNumber(event.target.value);
                setSelected(0);
              }}
              onKeyDown={onKeyDown}
            />
            <IconButton
              icon="backspace"
              label={t('app.keypad.delete')}
              disabled={number === ''}
              onClick={() => {
                setNumber((current) => current.slice(0, -1));
              }}
            />
          </div>
          {suggestions.length > 0 ? (
            <div className="suggest">
              <p className="suggest-title">
                {query === '' ? t('app.keypad.recent') : t('app.keypad.matches')}
              </p>
              <div
                id="dial-suggestions"
                role="listbox"
                aria-label={query === '' ? t('app.keypad.recent') : t('app.keypad.matches')}
              >
                {suggestions.map((suggestion, index) => (
                  <SuggestionRow
                    key={suggestion.id}
                    suggestion={suggestion}
                    query={query}
                    selected={index === activeIndex}
                    callable={callable}
                    locale={locale}
                    onSelect={() => {
                      setSelected(index);
                    }}
                    onCall={() => {
                      callParty(suggestion.party);
                    }}
                  />
                ))}
              </div>
            </div>
          ) : null}
        </div>
        <div>
          <div className="keypad" role="group" aria-label={t('app.keypad.label')}>
            {KEYS.map((key) => (
              <KeypadKey
                key={key.digit}
                digit={key.digit}
                letters={key.letters}
                onPress={(digit) => {
                  setNumber((current) => current + digit);
                  setSelected(0);
                }}
              />
            ))}
          </div>
          <div className="keypad-actions">
            <span />
            <button
              type="button"
              className="btn-call"
              aria-label={t('app.keypad.call')}
              aria-describedby={block === null ? undefined : 'dial-reason'}
              disabled={!callable || (query === '' && activeIndex === -1)}
              onClick={callNumber}
            >
              <Icon name="phone" />
            </button>
            <span />
          </div>
          {block === null ? null : (
            <p className="hint hint-center" id="dial-reason">
              {t(CALL_BLOCK_KEYS[block])}
            </p>
          )}
        </div>
      </div>
    </MainFrame>
  );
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

function SuggestionRow({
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
  const name = party.name ?? party.number;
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
              ? t('app.call_number', { number: party.number })
              : t('app.call_person', { name: party.name })
          }
          onClick={onCall}
        />
      }
    />
  );
}

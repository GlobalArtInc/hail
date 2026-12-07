import { useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { useKeyTone } from '../../audio/react';
import { useActions, useSnapshot } from '../../backend/react';
import { matchesQuery, partyFromContact, partyFromNumber } from '../../backend/party';
import type { Party } from '../../backend/types';
import { Banner, EmptyState, Icon, IconButton, KeypadKey, Select, StatusDot } from '../../design';
import { useLocale, useT } from '../../i18n/react';
import { MainFrame } from '../../shell/MainFrame';
import { hrefFor } from '../../router/route';
import { callBlock, dotFor } from '../../shell/status';
import { KEYPAD_KEYS, isDialKey } from '../keypadKeys';
import { useActionGuard } from '../useActionGuard';
import { SuggestionRow, uniqueRecent } from './DialerSuggestions';
import type { Suggestion } from './DialerSuggestions';
import { CALL_BLOCK_KEYS } from './labels';
import { useDialPrefill } from './prefill';

const MAX_MATCHES = 5;

export function Dialer() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const playKeyTone = useKeyTone();
  const [number, setNumber] = useState('');
  const [chosenAccount, setChosenAccount] = useState<string | null>(null);
  const [selected, setSelected] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const linked = useDialPrefill();
  const guard = useActionGuard(String(snapshot.calls.length));
  const [staleError] = useState(snapshot.error);
  const [appliedLink, setAppliedLink] = useState<number | null>(null);
  const invalidTarget = snapshot.error?.code === 'invalid-target' && snapshot.error !== staleError;
  const linkId = linked.prefill?.id ?? null;

  if (linked.prefill !== null && linkId !== appliedLink) {
    setAppliedLink(linkId);
    setNumber(linked.prefill.target);
    setSelected(0);
  }

  useEffect(() => {
    inputRef.current?.focus();
  }, [linkId]);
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
      guard.run(() => {
        linked.clear();
        actions.placeCall(accountId, party);
      });
    }
  };

  const callNumber = () => {
    const active = suggestions[activeIndex];
    if (linked.prefill !== null && number === linked.prefill.target) {
      callParty(partyFromNumber(linked.prefill.target));
    } else if (active !== undefined) {
      callParty(active.party);
    } else if (query !== '') {
      callParty(partyFromNumber(query));
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (
      !event.repeat &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      isDialKey(event.key)
    ) {
      playKeyTone(event.key);
    }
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

  const changeNumber = (value: string) => {
    setNumber(value);
    setSelected(0);
    if (invalidTarget) {
      actions.dismissError();
    }
  };

  const linkedNumber =
    linked.prefill !== null && number === linked.prefill.target ? linked.prefill.display : null;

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
              aria-invalid={invalidTarget ? true : undefined}
              aria-describedby={invalidTarget ? 'dial-invalid' : undefined}
              aria-autocomplete="list"
              aria-expanded={suggestions.length > 0}
              aria-controls="dial-suggestions"
              aria-activedescendant={activeId}
              placeholder={t('app.keypad.placeholder')}
              value={number}
              ref={inputRef}
              onChange={(event) => {
                changeNumber(event.target.value);
              }}
              onKeyDown={onKeyDown}
            />
            <IconButton
              icon="backspace"
              label={t('app.keypad.delete')}
              disabled={number === ''}
              onClick={() => {
                changeNumber(number.slice(0, -1));
              }}
            />
          </div>
          {invalidTarget ? (
            <p className="error-text" id="dial-invalid" role="alert">
              <Icon name="circle-alert" size="sm" />
              {t('error.invalid_target.body')}
            </p>
          ) : null}
          {linkedNumber === null ? null : (
            <Banner tone="info" icon="info" title={t('app.keypad.link.title')}>
              {t('app.keypad.link.body', { number: linkedNumber })}
            </Banner>
          )}
          {linked.failed ? (
            <Banner tone="warning" icon="triangle-alert">
              {t('app.keypad.link.failed')}
            </Banner>
          ) : null}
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
                    callable={callable && !guard.busy}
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
            {KEYPAD_KEYS.map((key) => (
              <KeypadKey
                key={key.digit}
                digit={key.digit}
                letters={key.letters}
                onPress={(digit) => {
                  playKeyTone(digit);
                  changeNumber(number + digit);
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
              disabled={!callable || guard.busy || (query === '' && activeIndex === -1)}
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

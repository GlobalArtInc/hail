import { useEffect, useState } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import type { Call, QualityLevel } from '../../backend/types';
import {
  Avatar,
  Banner,
  Button,
  Chip,
  Icon,
  KeypadKey,
  LiveRegion,
  QualityBars,
  Spinner,
} from '../../design';
import type { IconName } from '../../design';
import { formatDuration } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';
import type { Locale, Translate, TranslationKey } from '../../i18n';
import { hrefFor, useNavigate } from '../../router/route';
import { MainFrame } from '../../shell/MainFrame';
import { useCompact } from '../../shell/useCompact';
import { TransferSheet } from './TransferSheet';

interface KeySpec {
  readonly digit: string;
  readonly letters: string;
}

interface ControlProps {
  readonly icon: IconName;
  readonly label: string;
  readonly pressed?: boolean | undefined;
  readonly disabled?: boolean | undefined;
  readonly end?: boolean | undefined;
  readonly onClick: () => void;
}

const DTMF_KEYS: readonly KeySpec[] = [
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

const DTMF_PATTERN = /^[0-9*#]$/;
const MAX_LINES = 2;

const QUALITY_KEYS: Readonly<Record<QualityLevel, TranslationKey>> = {
  good: 'app.quality.good',
  fair: 'app.quality.fair',
  poor: 'app.quality.poor',
};

function Control({ icon, label, pressed, disabled, end, onClick }: ControlProps) {
  return (
    <button
      type="button"
      className={`ctl${end === true ? ' ctl-end' : ''}`}
      aria-pressed={pressed}
      disabled={disabled}
      onClick={onClick}
    >
      <span className="ctl-btn">
        <Icon name={icon} size="lg" />
      </span>
      <span>{label}</span>
    </button>
  );
}

function lineStatus(call: Call, t: Translate, locale: Locale): string {
  if (call.reconnecting) {
    return t('app.call.reconnecting');
  }
  switch (call.phase) {
    case 'ringing':
      return t('app.call.calling');
    case 'talking':
      return t('app.call.talking', { time: formatDuration(call.elapsedSeconds, locale) });
    case 'held':
      return t('app.call.on_hold', { time: formatDuration(call.heldSeconds, locale) });
    case 'consult-waiting':
      return t('app.transfer.waiting');
  }
}

export function CallScreen() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const navigate = useNavigate();
  const compact = useCompact();
  const [keypadOpen, setKeypadOpen] = useState(false);
  const [transferOpen, setTransferOpen] = useState(false);
  const focused =
    snapshot.calls.find((call) => call.id === snapshot.focusedCallId) ?? snapshot.calls[0];
  const focusedId = focused?.id ?? null;

  useEffect(() => {
    if (!keypadOpen || transferOpen || focusedId === null) {
      return undefined;
    }
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      const typing = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
      if (!event.repeat && !typing && DTMF_PATTERN.test(event.key)) {
        actions.sendDtmf(focusedId, event.key);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
    };
  }, [keypadOpen, transferOpen, focusedId, actions]);

  if (focused === undefined) {
    return null;
  }

  const account = snapshot.accounts.find((entry) => entry.id === focused.accountId);
  const name = focused.party.name ?? focused.party.number;
  const number =
    focused.party.extension === null
      ? focused.party.number
      : t('app.directory.ext', { ext: focused.party.extension });
  const ringing = focused.phase === 'ringing';
  const held = focused.phase === 'held';
  const consulting = snapshot.transfer?.consultCallId === focused.id;
  const waitingForTransfer = snapshot.transfer?.originalCallId === focused.id;
  const consultTarget = consulting
    ? name
    : (snapshot.calls.find((call) => call.id === snapshot.transfer?.consultCallId)?.party.name ??
      '');

  return (
    <MainFrame route="call" title={t('app.call.title')} paneClass="pane-flex">
      <LiveRegion>
        {focused.reconnecting ? (
          <div className="pane-banner">
            <Banner tone="warning" icon="wifi" title={t('app.call.reconnect.title')}>
              {t('app.call.reconnect.body')}
            </Banner>
          </div>
        ) : null}
        {focused.encrypted ? null : (
          <div className="pane-banner">
            <Banner tone="warning" icon="lock-open" title={t('app.call.insecure.title')}>
              {t('app.call.insecure.body')}
            </Banner>
          </div>
        )}
      </LiveRegion>
      <div className={`lines${compact ? ' lines-stacked' : ''}`}>
        {snapshot.calls.map((call) => (
          <button
            key={call.id}
            type="button"
            className="line-card"
            aria-current={call.id === focused.id ? 'true' : undefined}
            onClick={() => {
              actions.focusCall(call.id);
            }}
          >
            <Avatar name={call.party.name} />
            <div>
              <strong>{call.party.name ?? call.party.number}</strong>
              <span
                className={
                  call.phase === 'held' || call.phase === 'consult-waiting'
                    ? 'state-hold'
                    : undefined
                }
              >
                {lineStatus(call, t, locale)}
              </span>
            </div>
            {call.phase === 'held' || call.phase === 'consult-waiting' ? (
              <Icon name="pause" />
            ) : null}
          </button>
        ))}
      </div>
      {consulting ? (
        <div className="consult-bar" role="status">
          <Icon name="transfer" />
          <div>
            <strong>{t('app.transfer.consult.title', { target: consultTarget })}</strong>
            <span>{t('app.transfer.consult.body')}</span>
          </div>
          <Button
            onClick={() => {
              actions.cancelTransfer();
            }}
          >
            {t('app.transfer.cancel')}
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              actions.completeTransfer();
            }}
          >
            {t('app.transfer.complete')}
          </Button>
        </div>
      ) : null}
      <div className="call-focus">
        {keypadOpen ? null : <Avatar name={focused.party.name} size="lg" />}
        <h2 className="call-name">{name}</h2>
        <p className="call-sub">{t('app.call.via', { number, account: account?.label ?? '' })}</p>
        <p className="call-timer" role="timer">
          {ringing ? t('app.call.ringing') : formatDuration(focused.elapsedSeconds, locale)}
        </p>
        <div className="call-meta">
          {focused.encrypted ? (
            <Chip icon="lock">{t('app.call.encrypted')}</Chip>
          ) : (
            <Chip icon="lock-open" tone="warning">
              {t('app.call.not_encrypted')}
            </Chip>
          )}
          {focused.reconnecting ? (
            <span className="chip">
              <Spinner inline />
              {t('app.call.reconnecting')}
            </span>
          ) : null}
          {!focused.reconnecting && focused.quality !== null ? (
            <a className="chip chip-link" href={hrefFor('diagnostics')}>
              <QualityBars level={focused.quality} />
              <span>{t('app.call.quality', { level: t(QUALITY_KEYS[focused.quality]) })}</span>
            </a>
          ) : null}
        </div>
      </div>
      {keypadOpen ? (
        <div className="dtmf">
          <p className="dtmf-sent" aria-live="polite">
            {focused.dtmfSent.split('').join(' ')}
          </p>
          <div className="keypad" role="group" aria-label={t('app.call.keypad')}>
            {DTMF_KEYS.map((key) => (
              <KeypadKey
                key={key.digit}
                digit={key.digit}
                letters={key.letters}
                onPress={(digit) => {
                  actions.sendDtmf(focused.id, digit);
                }}
              />
            ))}
          </div>
          <div className="row">
            <Button
              onClick={() => {
                setKeypadOpen(false);
              }}
            >
              {t('app.call.hide_keypad')}
            </Button>
          </div>
          <div className="end-row">
            <Control
              icon="phone-off"
              label={ringing ? t('app.call.cancel') : t('app.call.end')}
              end
              onClick={() => {
                actions.hangUp(focused.id);
              }}
            />
          </div>
        </div>
      ) : (
        <div className="ctls">
          <Control
            icon="mic-off"
            label={t('app.call.mute')}
            pressed={focused.muted}
            disabled={ringing}
            onClick={() => {
              actions.toggleMute(focused.id);
            }}
          />
          <Control
            icon="keypad"
            label={t('app.call.keypad')}
            pressed={false}
            disabled={ringing}
            onClick={() => {
              setKeypadOpen(true);
            }}
          />
          <Control
            icon="pause"
            label={t('app.call.hold')}
            pressed={held}
            disabled={ringing || consulting || waitingForTransfer}
            onClick={() => {
              actions.toggleHold(focused.id);
            }}
          />
          <Control
            icon="transfer"
            label={t('app.call.transfer')}
            disabled={ringing || consulting || waitingForTransfer}
            onClick={() => {
              setTransferOpen(true);
            }}
          />
          <Control
            icon="plus"
            label={t('app.call.add')}
            disabled={snapshot.calls.length >= MAX_LINES || consulting}
            onClick={() => {
              navigate('keypad');
            }}
          />
          <Control
            icon="headphones"
            label={t('app.call.audio')}
            onClick={() => {
              navigate('settings-audio');
            }}
          />
          <Control
            icon="phone-off"
            label={ringing ? t('app.call.cancel') : t('app.call.end')}
            end
            onClick={() => {
              actions.hangUp(focused.id);
            }}
          />
        </div>
      )}
      {transferOpen ? (
        <TransferSheet
          call={focused}
          onClose={() => {
            setTransferOpen(false);
          }}
        />
      ) : null}
    </MainFrame>
  );
}

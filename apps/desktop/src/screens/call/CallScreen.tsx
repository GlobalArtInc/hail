import { useState } from 'react';
import { displayNumber, partyLabel, partyTitle } from '../../backend/party';
import { useSnapshot } from '../../backend/react';
import type { QualityLevel } from '../../backend/types';
import { Avatar, Banner, Chip, EmptyState, LiveRegion, QualityBars, Spinner } from '../../design';
import { formatDuration } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import { hrefFor } from '../../router/route';
import { MainFrame } from '../../shell/MainFrame';
import { CallControls } from './CallControls';
import { DtmfPad } from './DtmfPad';
import { LineCards } from './LineCards';
import { TransferBars } from './TransferBars';
import { TransferSheet } from './TransferSheet';

const QUALITY_KEYS: Readonly<Record<QualityLevel, TranslationKey>> = {
  good: 'app.quality.good',
  fair: 'app.quality.fair',
  poor: 'app.quality.poor',
};

export function CallScreen() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const [keypadFor, setKeypadFor] = useState<string | null>(null);
  const [transferFor, setTransferFor] = useState<string | null>(null);
  const focused =
    snapshot.calls.find((call) => call.id === snapshot.focusedCallId) ?? snapshot.calls[0];

  if (focused === undefined) {
    return (
      <MainFrame route="call" title={t('app.call.title')} paneClass="pane-flex">
        <EmptyState
          icon="phone"
          title={t('app.call.none.title')}
          body={t('app.call.none.body')}
          actions={
            <a className="btn btn-primary" href={hrefFor('keypad')}>
              {t('app.call.none.open_keypad')}
            </a>
          }
        />
      </MainFrame>
    );
  }

  const keypadOpen = keypadFor === focused.id;
  const account = snapshot.accounts.find((entry) => entry.id === focused.accountId);
  const number =
    focused.party.extension === null
      ? displayNumber(focused.party.number)
      : t('app.directory.ext', { ext: focused.party.extension });
  const ringing = focused.phase === 'ringing';
  const transferring = transferFor === focused.id;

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
      <LineCards />
      <TransferBars />
      <div className="call-focus">
        {keypadOpen ? null : <Avatar name={focused.party.name} size="lg" />}
        <h2 className="call-name" title={partyTitle(focused.party)}>
          {partyLabel(focused.party)}
        </h2>
        <p className="call-sub">{t('app.call.via', { number, account: account?.label ?? '' })}</p>
        <p className="call-timer" role="timer">
          {ringing
            ? focused.direction === 'incoming'
              ? t('app.call.answering')
              : t('app.call.ringing')
            : formatDuration(focused.elapsedSeconds, locale)}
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
        <DtmfPad
          call={focused}
          suspended={transferring}
          onHide={() => {
            setKeypadFor(null);
          }}
        />
      ) : (
        <CallControls
          call={focused}
          keypadOpen={false}
          onKeypad={() => {
            setKeypadFor(focused.id);
          }}
          onTransfer={() => {
            setTransferFor(focused.id);
          }}
        />
      )}
      {transferring ? (
        <TransferSheet
          call={focused}
          onClose={() => {
            setTransferFor(null);
          }}
        />
      ) : null}
    </MainFrame>
  );
}

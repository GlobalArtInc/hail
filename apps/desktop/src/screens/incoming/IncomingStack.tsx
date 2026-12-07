import { useActions, useSnapshot } from '../../backend/react';
import { displayNumber, partyTitle } from '../../backend/party';
import type { IncomingCall } from '../../backend/types';
import { Avatar, Button, DevBadge, Icon } from '../../design';
import { useT } from '../../i18n/react';
import { useActionGuard } from '../useActionGuard';

interface IncomingCardProps {
  readonly call: IncomingCall;
  readonly accountLabel: string;
  readonly onCall: boolean;
  readonly devMode: boolean;
}

interface IncomingStackProps {
  readonly standalone?: boolean | undefined;
}

function IncomingCard({ call, accountLabel, onCall, devMode }: IncomingCardProps) {
  const t = useT();
  const actions = useActions();
  const guard = useActionGuard(call.id);
  const number = displayNumber(call.party.number);
  const name = call.party.name ?? number;
  const detail =
    call.party.name === null
      ? t('app.incoming.unknown')
      : call.party.extension === null
        ? number
        : t('app.directory.ext', { ext: call.party.extension });
  return (
    <section
      className="incoming"
      role="alertdialog"
      aria-labelledby={`${call.id}-name`}
      aria-describedby={`${call.id}-detail`}
    >
      <div className="incoming-top">
        <Avatar name={call.party.name} size="lg" />
        <div>
          <span className="incoming-label">
            <Icon name="phone" size="sm" />
            <span>{t('app.incoming.to', { account: accountLabel })}</span>
            {devMode ? <DevBadge /> : null}
          </span>
          <h2 className="incoming-name" id={`${call.id}-name`} title={partyTitle(call.party)}>
            {name}
          </h2>
          <span className="incoming-num" id={`${call.id}-detail`} title={call.party.number}>
            {detail}
          </span>
        </div>
      </div>
      <div className="incoming-actions">
        <Button
          variant="danger"
          icon="phone-off"
          disabled={guard.busy}
          onClick={() => {
            guard.run(() => {
              actions.decline(call.id);
            });
          }}
        >
          {t('app.incoming.decline')}
        </Button>
        <Button
          variant="success"
          icon={onCall ? 'pause' : 'phone'}
          disabled={guard.busy}
          onClick={() => {
            guard.run(() => {
              actions.answer(call.id);
            });
          }}
        >
          {onCall ? t('app.incoming.hold_answer') : t('app.incoming.answer')}
        </Button>
      </div>
    </section>
  );
}

export function IncomingStack({ standalone = false }: IncomingStackProps) {
  const t = useT();
  const snapshot = useSnapshot();
  if (snapshot.incoming.length === 0) {
    return null;
  }
  return (
    <div className="incoming-stack" role="group" aria-label={t('app.incoming.list')}>
      {snapshot.incoming.map((call) => (
        <IncomingCard
          key={call.id}
          call={call}
          accountLabel={
            call.accountLabel ??
            snapshot.accounts.find((account) => account.id === call.accountId)?.label ??
            ''
          }
          onCall={snapshot.calls.length > 0 || (standalone && call.waiting === true)}
          devMode={snapshot.devMode}
        />
      ))}
    </div>
  );
}

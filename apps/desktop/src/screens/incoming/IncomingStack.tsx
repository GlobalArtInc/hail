import { useActions, useSnapshot } from '../../backend/react';
import type { IncomingCall } from '../../backend/types';
import { Avatar, Button, DevBadge, Icon } from '../../design';
import { useT } from '../../i18n/react';

interface IncomingCardProps {
  readonly call: IncomingCall;
  readonly accountLabel: string;
  readonly onCall: boolean;
  readonly devMode: boolean;
}

function IncomingCard({ call, accountLabel, onCall, devMode }: IncomingCardProps) {
  const t = useT();
  const actions = useActions();
  const name = call.party.name ?? call.party.number;
  const detail =
    call.party.name === null
      ? t('app.incoming.unknown')
      : call.party.extension === null
        ? call.party.number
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
          <h2 className="incoming-name" id={`${call.id}-name`}>
            {name}
          </h2>
          <span className="incoming-num" id={`${call.id}-detail`}>
            {detail}
          </span>
        </div>
      </div>
      <div className="incoming-actions">
        <Button
          variant="danger"
          icon="phone-off"
          onClick={() => {
            actions.decline(call.id);
          }}
        >
          {t('app.incoming.decline')}
        </Button>
        <Button
          variant="success"
          icon={onCall ? 'pause' : 'phone'}
          onClick={() => {
            actions.answer(call.id);
          }}
        >
          {onCall ? t('app.incoming.hold_answer') : t('app.incoming.answer')}
        </Button>
      </div>
    </section>
  );
}

export function IncomingStack() {
  const snapshot = useSnapshot();
  if (snapshot.incoming.length === 0) {
    return null;
  }
  return (
    <div className="incoming-stack">
      {snapshot.incoming.map((call) => (
        <IncomingCard
          key={call.id}
          call={call}
          accountLabel={
            snapshot.accounts.find((account) => account.id === call.accountId)?.label ?? ''
          }
          onCall={snapshot.calls.length > 0}
          devMode={snapshot.devMode}
        />
      ))}
    </div>
  );
}

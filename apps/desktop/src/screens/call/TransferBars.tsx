import { useActions, useSnapshot } from '../../backend/react';
import { displayNumber, partyLabel } from '../../backend/party';
import type { Call } from '../../backend/types';
import { Button, Icon } from '../../design';
import { useT } from '../../i18n/react';
import { useActionGuard } from '../useActionGuard';
import { blindStage, stageText } from './callText';

interface RequestBarProps {
  readonly call: Call;
}

function RequestBar({ call }: RequestBarProps) {
  const t = useT();
  const actions = useActions();
  const request = call.transferRequest;
  const guard = useActionGuard(`${call.id}:${request?.id ?? ''}`);
  if (request === null) {
    return null;
  }
  return (
    <div className="consult-bar" role="group" aria-label={t('app.transfer.request.label')}>
      <Icon name="transfer" />
      <div>
        <strong>
          {t('app.transfer.request.title', {
            name: partyLabel(call.party),
            target: displayNumber(request.target),
          })}
        </strong>
        <span>{t('app.transfer.request.body')}</span>
      </div>
      <Button
        disabled={guard.busy}
        onClick={() => {
          guard.run(() => {
            actions.rejectTransferRequest(request.id);
          });
        }}
      >
        {t('app.transfer.request.reject')}
      </Button>
      <Button
        variant="primary"
        disabled={guard.busy}
        onClick={() => {
          guard.run(() => {
            actions.acceptTransferRequest(request.id);
          });
        }}
      >
        {t('app.transfer.request.accept')}
      </Button>
    </div>
  );
}

function ConsultBar() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const transfer = snapshot.transfer;
  const consult = snapshot.calls.find((call) => call.id === transfer?.consultCallId);
  const guard = useActionGuard(
    `${transfer?.originalCallId ?? ''}:${transfer?.consultCallId ?? ''}:${consult?.phase ?? ''}`,
  );
  if (transfer === null || consult === undefined) {
    return null;
  }
  const target = partyLabel(consult.party);
  const connected = consult.phase === 'talking';
  return (
    <div className="consult-bar" role="group" aria-label={t('app.transfer.consult.label')}>
      <Icon name="transfer" />
      <div>
        <strong>
          {connected
            ? t('app.transfer.consult.title', { target })
            : t('app.transfer.consult.calling', { target })}
        </strong>
        <span>{t('app.transfer.consult.body')}</span>
      </div>
      <Button
        disabled={guard.busy || consult.ending}
        onClick={() => {
          guard.run(() => {
            actions.cancelTransfer();
          });
        }}
      >
        {t('app.transfer.cancel')}
      </Button>
      <Button
        variant="primary"
        disabled={guard.busy || !connected || consult.ending}
        onClick={() => {
          guard.run(() => {
            actions.completeTransfer();
          });
        }}
      >
        {t('app.transfer.complete')}
      </Button>
    </div>
  );
}

export function TransferBars() {
  const t = useT();
  const snapshot = useSnapshot();
  const blind = snapshot.calls.filter((call) => blindStage(call) !== null);
  return (
    <>
      {snapshot.calls.map((call) => (
        <RequestBar key={call.id} call={call} />
      ))}
      <ConsultBar />
      <div role="status">
        {blind.map((call) => {
          const stage = blindStage(call);
          return stage === null ? null : (
            <div key={call.id} className="consult-bar">
              <Icon name="transfer" />
              <div>
                <strong>{t('app.transfer.blind.title', { name: partyLabel(call.party) })}</strong>
                <span>{stageText(stage, t)}</span>
              </div>
            </div>
          );
        })}
      </div>
    </>
  );
}

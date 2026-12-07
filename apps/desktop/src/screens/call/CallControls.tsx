import { useActions, useSnapshot } from '../../backend/react';
import type { Call } from '../../backend/types';
import { Icon } from '../../design';
import type { IconName } from '../../design';
import { useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';
import { useActionGuard } from '../useActionGuard';
import { blindStage } from './callText';

interface ControlProps {
  readonly icon: IconName;
  readonly label: string;
  readonly pressed?: boolean | undefined;
  readonly disabled?: boolean | undefined;
  readonly end?: boolean | undefined;
  readonly onClick: () => void;
}

interface CallControlsProps {
  readonly call: Call;
  readonly keypadOpen: boolean;
  readonly onKeypad: () => void;
  readonly onTransfer: () => void;
}

const MAX_LINES = 2;

export function Control({ icon, label, pressed, disabled, end, onClick }: ControlProps) {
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

interface HangUpControlProps {
  readonly call: Call;
}

export function HangUpControl({ call }: HangUpControlProps) {
  const t = useT();
  const actions = useActions();
  const guard = useActionGuard(`${call.id}:${String(call.ending)}`);
  return (
    <Control
      icon="phone-off"
      label={call.phase === 'ringing' ? t('app.call.cancel') : t('app.call.end')}
      end
      disabled={guard.busy || call.ending}
      onClick={() => {
        guard.run(() => {
          actions.hangUp(call.id);
        });
      }}
    />
  );
}

export function CallControls({ call, keypadOpen, onKeypad, onTransfer }: CallControlsProps) {
  const t = useT();
  const actions = useActions();
  const navigate = useNavigate();
  const snapshot = useSnapshot();
  const muteGuard = useActionGuard(`${call.id}:${String(call.muted)}`);
  const holdGuard = useActionGuard(`${call.id}:${call.phase}:${String(call.holdPending)}`);
  const ringing = call.phase === 'ringing';
  const held = call.phase === 'held';
  const consulting = snapshot.transfer?.consultCallId === call.id;
  const waitingForTransfer = snapshot.transfer?.originalCallId === call.id;
  const transferring = blindStage(call) !== null;
  const busy = ringing || call.ending;
  const idle = !consulting && !waitingForTransfer && !transferring;

  if (keypadOpen) {
    return null;
  }
  return (
    <div className="ctls">
      <Control
        icon="mic-off"
        label={t('app.call.mute')}
        pressed={call.muted}
        disabled={busy || muteGuard.busy}
        onClick={() => {
          muteGuard.run(() => {
            actions.toggleMute(call.id);
          });
        }}
      />
      <Control
        icon="keypad"
        label={t('app.call.keypad')}
        pressed={false}
        disabled={call.phase !== 'talking' || call.ending}
        onClick={onKeypad}
      />
      <Control
        icon="pause"
        label={t('app.call.hold')}
        pressed={held}
        disabled={busy || !idle || call.holdPending || holdGuard.busy}
        onClick={() => {
          holdGuard.run(() => {
            actions.toggleHold(call.id);
          });
        }}
      />
      <Control
        icon="transfer"
        label={t('app.call.transfer')}
        disabled={busy || !idle}
        onClick={onTransfer}
      />
      <Control
        icon="plus"
        label={t('app.call.add')}
        disabled={snapshot.calls.length >= MAX_LINES || consulting || waitingForTransfer}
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
      <HangUpControl call={call} />
    </div>
  );
}

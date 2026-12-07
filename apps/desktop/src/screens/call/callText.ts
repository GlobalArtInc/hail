import type { Call, Party, TransferStage } from '../../backend/types';
import { displayNumber } from '../../backend/party';
import { formatDuration } from '../../i18n';
import type { Locale, Translate, TranslationKey } from '../../i18n';

const STAGE_KEYS: Readonly<Record<TransferStage, TranslationKey>> = {
  requested: 'app.transfer.stage.requested',
  trying: 'app.transfer.stage.trying',
  ringing: 'app.transfer.stage.ringing',
  succeeded: 'app.transfer.stage.succeeded',
};

export function partyName(party: Party): string {
  return party.name ?? displayNumber(party.number);
}

export function blindStage(call: Call): TransferStage | null {
  return call.transfer.kind === 'blind' ? call.transfer.stage : null;
}

export function isHeld(call: Call): boolean {
  return call.phase === 'held' || call.phase === 'consult-waiting';
}

export function lineStatus(call: Call, t: Translate, locale: Locale): string {
  const stage = blindStage(call);
  if (call.ending) {
    return t('app.call.ending');
  }
  if (call.reconnecting) {
    return t('app.call.reconnecting');
  }
  if (stage !== null) {
    return t(STAGE_KEYS[stage]);
  }
  switch (call.phase) {
    case 'ringing':
      return call.direction === 'incoming' ? t('app.call.answering') : t('app.call.calling');
    case 'talking':
      return call.remoteHold
        ? t('app.call.remote_hold')
        : t('app.call.talking', { time: formatDuration(call.elapsedSeconds, locale) });
    case 'held':
      return call.holdPending
        ? t('app.call.holding')
        : t('app.call.on_hold', { time: formatDuration(call.heldSeconds, locale) });
    case 'consult-waiting':
      return t('app.transfer.waiting');
  }
}

export function stageText(stage: TransferStage, t: Translate): string {
  return t(STAGE_KEYS[stage]);
}

import type { TranslationKey } from '../i18n';
import type { CallFailure, CallFailureReason } from '../backend/types';

const STATUS_KEYS: Readonly<Record<number, TranslationKey>> = {
  404: 'app.callfail.reason.not_found',
  484: 'app.callfail.reason.incomplete',
  401: 'app.callfail.reason.forbidden',
  403: 'app.callfail.reason.forbidden',
  407: 'app.callfail.reason.forbidden',
  480: 'app.callfail.reason.unavailable',
  408: 'app.callfail.reason.unavailable',
  486: 'app.callfail.reason.busy',
  600: 'app.callfail.reason.busy',
  488: 'app.callfail.reason.media',
  606: 'app.callfail.reason.media',
};

const REASON_KEYS: Readonly<Record<CallFailureReason, TranslationKey>> = {
  rejected: 'app.callfail.reason.failed',
  busy: 'app.callfail.reason.busy',
  'no-answer': 'app.callfail.reason.no_answer',
  failed: 'app.callfail.reason.failed',
  network: 'app.callfail.reason.network',
  other: 'app.callfail.reason.other',
};

function within(status: number, first: number, last: number): boolean {
  return status >= first && status <= last;
}

export function failureReasonKey(failure: CallFailure): TranslationKey {
  const { status } = failure;
  if (status === null) {
    return REASON_KEYS[failure.reason];
  }
  const known = STATUS_KEYS[status];
  if (known !== undefined) {
    return known;
  }
  if (within(status, 500, 599)) {
    return 'app.callfail.reason.server';
  }
  if (within(status, 400, 499) || within(status, 600, 699)) {
    return 'app.callfail.reason.refused';
  }
  return REASON_KEYS[failure.reason];
}

import type {
  Account,
  AccountStatus,
  AppSnapshot,
  RegistrationFailure,
  RegistrationFailureReason,
} from '../backend/types';
import type { DotTone } from '../design';
import type { TranslationKey } from '../i18n';

export type RegistrationSummary =
  'registered' | 'registering' | 'unregistered' | 'offline' | 'update';

export const ACCOUNT_STATUS_KEYS: Readonly<Record<AccountStatus, TranslationKey>> = {
  registered: 'app.account.registered',
  registering: 'app.account.registering',
  failed: 'app.account.failed',
  'waiting-network': 'app.account.waiting_network',
  'needs-update': 'app.account.needs_update',
  paused: 'app.account.paused',
  'off-by-policy': 'app.account.off_by_policy',
};

const FAILURE_LABEL_KEYS: Readonly<Record<RegistrationFailureReason, TranslationKey>> = {
  credentials: 'app.account.failed_reason.credentials',
  forbidden: 'app.account.failed_reason.forbidden',
  limit: 'app.account.failed_reason.limit',
  'not-found': 'app.account.failed_reason.not_found',
  tls: 'app.account.failed_reason.tls',
  server: 'app.account.failed_reason.server',
  other: 'app.account.failed_reason.other',
};

const FAILURE_BODY_KEYS: Readonly<Record<RegistrationFailureReason, TranslationKey>> = {
  credentials: 'app.reg_failed.body.credentials',
  forbidden: 'app.reg_failed.body.forbidden',
  limit: 'app.reg_failed.body.limit',
  'not-found': 'app.reg_failed.body.not_found',
  tls: 'app.reg_failed.body.tls',
  server: 'app.reg_failed.body.server',
  other: 'app.reg_failed.body.other',
};

export function failureLabelKey(account: Account): TranslationKey {
  if (account.status === 'failed' && account.registrationFailure !== null) {
    return FAILURE_LABEL_KEYS[account.registrationFailure.reason];
  }
  return ACCOUNT_STATUS_KEYS[account.status];
}

export function failureBodyKey(failure: RegistrationFailure | null): TranslationKey {
  return FAILURE_BODY_KEYS[failure?.reason ?? 'other'];
}

const ACCOUNT_DOT: Readonly<Record<AccountStatus, DotTone>> = {
  registered: 'success',
  registering: 'ring',
  failed: 'danger',
  'waiting-network': 'ring',
  'needs-update': 'ring',
  paused: 'ring',
  'off-by-policy': 'ring',
};

export function dotFor(account: Account): DotTone {
  return ACCOUNT_DOT[account.status];
}

export function summarize(snapshot: AppSnapshot): RegistrationSummary {
  if (snapshot.network === 'offline') {
    return 'offline';
  }
  if (
    snapshot.accounts.some(
      (account) => account.status === 'needs-update' || account.status === 'paused',
    )
  ) {
    return 'update';
  }
  if (snapshot.accounts.some((account) => account.status === 'failed')) {
    return 'unregistered';
  }
  if (snapshot.accounts.some((account) => account.status === 'registering')) {
    return 'registering';
  }
  return 'registered';
}

export type CallBlock = 'offline' | 'no-account' | 'account-unavailable';

export function pickAccount(
  accounts: readonly Account[],
  preferredId: string | null,
): Account | undefined {
  return (
    accounts.find((account) => account.id === preferredId) ??
    accounts.find((account) => account.status === 'registered') ??
    accounts[0]
  );
}

export function callBlock(snapshot: AppSnapshot, account: Account | undefined): CallBlock | null {
  if (snapshot.network === 'offline') {
    return 'offline';
  }
  if (account === undefined) {
    return 'no-account';
  }
  return account.status === 'registered' ? null : 'account-unavailable';
}

export function canPlaceCall(snapshot: AppSnapshot, preferredId: string | null): boolean {
  return callBlock(snapshot, pickAccount(snapshot.accounts, preferredId)) === null;
}

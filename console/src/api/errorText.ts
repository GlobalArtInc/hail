import type { MessageKey } from '../i18n';
import { isApiError } from './errors';

const BY_CODE: Readonly<Record<string, MessageKey>> = {
  cannot_disable_self: 'console.common.cannot_disable_self',
  cannot_revoke_self: 'console.common.cannot_revoke_self',
  console_sign_in_method: 'console.common.console_sign_in_method',
  last_admin: 'console.common.last_admin',
  precondition_failed: 'console.common.conflict',
  precondition_required: 'console.common.conflict',
  conflict: 'console.common.state_conflict',
  forbidden: 'console.common.forbidden',
  csrf_invalid: 'console.common.csrf_invalid',
  unauthenticated: 'console.common.session_expired',
  network_error: 'console.common.network_error',
  avatar_too_large: 'console.user.avatar.error.too_large',
  avatar_unsupported_format: 'console.user.avatar.error.unsupported_format',
  avatar_dimensions: 'console.user.avatar.error.dimensions',
  avatar_invalid: 'console.user.avatar.error.invalid',
  avatar_busy: 'console.user.avatar.error.busy',
  rate_limited: 'console.common.rate_limited',
  service_unavailable: 'console.common.unavailable',
  not_found: 'console.common.not_found',
  idempotency_conflict: 'console.common.idempotency_conflict',
  email_taken: 'console.common.email_taken',
  group_name_taken: 'console.common.group_name_taken',
  last_auth_method: 'console.methods.last_error',
  sip_server_in_use: 'console.common.sip_server_in_use',
  assignment_exists: 'console.common.assignment_exists',
  bad_request: 'console.common.bad_request',
  validation_failed: 'console.common.validation_failed',
};

const STALE_CODES: readonly string[] = ['precondition_failed', 'precondition_required'];

export function errorCode(error: unknown): string {
  return isApiError(error) ? error.code : '';
}

export function errorMessageKey(error: unknown): MessageKey {
  return BY_CODE[errorCode(error)] ?? 'console.common.error.body';
}

export function isStale(error: unknown): boolean {
  return STALE_CODES.includes(errorCode(error));
}

export function isForbidden(error: unknown): boolean {
  return errorCode(error) === 'forbidden';
}

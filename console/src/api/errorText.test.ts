import { describe, expect, it } from 'vitest';
import { t } from '../i18n';
import type { KnownErrorCode } from './contract';
import { errorMessageKey, isStale } from './errorText';
import { problem } from './errors';

type ExplainedCode = Exclude<KnownErrorCode, 'internal_error'> | 'bad_request';

const STATUS = {
  unauthenticated: 401,
  forbidden: 403,
  csrf_invalid: 403,
  not_found: 404,
  validation_failed: 422,
  conflict: 409,
  precondition_failed: 412,
  precondition_required: 428,
  email_taken: 409,
  group_name_taken: 409,
  sip_server_in_use: 409,
  assignment_exists: 409,
  last_auth_method: 409,
  last_admin: 409,
  cannot_disable_self: 409,
  cannot_revoke_self: 409,
  console_sign_in_method: 409,
  idempotency_conflict: 409,
  avatar_too_large: 413,
  avatar_unsupported_format: 415,
  avatar_dimensions: 422,
  avatar_invalid: 422,
  avatar_busy: 503,
  rate_limited: 429,
  service_unavailable: 503,
  bad_request: 400,
} satisfies Record<ExplainedCode, number>;

describe('error texts by code', () => {
  it('explains every code the admin API documents, except the internal error', () => {
    for (const [code, status] of Object.entries(STATUS)) {
      expect(errorMessageKey(problem(status, code)), code).not.toBe('console.common.error.body');
    }
    expect(errorMessageKey(problem(500, 'internal_error'))).toBe('console.common.error.body');
  });

  it('keeps the stale-version text for 412 and 428 only, and a neutral text for conflict', () => {
    const conflict = problem(409, 'conflict');
    expect(errorMessageKey(conflict)).not.toBe('console.common.conflict');
    expect(t(errorMessageKey(conflict))).not.toMatch(/Someone else|Reload/);
    expect(isStale(conflict)).toBe(false);
    for (const [status, code] of [
      [412, 'precondition_failed'],
      [428, 'precondition_required'],
    ] as const) {
      expect(errorMessageKey(problem(status, code))).toBe('console.common.conflict');
      expect(isStale(problem(status, code))).toBe(true);
    }
  });

  it('tells the administrator why a SIP server cannot be deleted', () => {
    expect(t(errorMessageKey(problem(409, 'sip_server_in_use')))).toMatch(/still has SIP accounts/);
  });
});

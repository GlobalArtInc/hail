import { describe, expect, it } from 'vitest';
import type { AuthMethod } from '../api/contract';
import { DEFAULT_MIN_PASSWORD_LENGTH, passwordMinLength, validateNewPassword } from './rules';

function method(minLength: number): AuthMethod {
  return {
    id: 'local',
    type: 'password',
    label: 'Password',
    enabled: true,
    position: 1,
    user_count: 1,
    settings: { min_length: minLength, lockout_after: 5, lockout_minutes: 15 },
    etag: '"m1"',
  };
}

describe('new password length', () => {
  it('follows a minimum of 8 and of 20', () => {
    expect(validateNewPassword('a'.repeat(7), 8)?.code).toBe('too_short');
    expect(validateNewPassword('a'.repeat(8), 8)).toBeNull();
    expect(validateNewPassword('a'.repeat(19), 20)?.code).toBe('too_short');
    expect(validateNewPassword('a'.repeat(20), 20)).toBeNull();
  });

  it('reads the minimum from the password method and falls back to the contract default', () => {
    expect(passwordMinLength([method(8)])).toBe(8);
    expect(passwordMinLength([method(20)])).toBe(20);
    expect(passwordMinLength([])).toBe(DEFAULT_MIN_PASSWORD_LENGTH);
    expect(passwordMinLength([method(3)])).toBe(DEFAULT_MIN_PASSWORD_LENGTH);
    expect(passwordMinLength([{ ...method(20), settings: null }])).toBe(
      DEFAULT_MIN_PASSWORD_LENGTH,
    );
  });
});

import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { AuditEntry } from './api/contract';
import { auditActionLabel, isKnownAuditAction } from './audit';

const ROOT = resolve(process.cwd());
const CODES_MARKER = 'Codes used in stage 1:';

function entry(action: string): AuditEntry {
  return {
    id: 'audit-1',
    time: '2026-12-05T09:00:00Z',
    actor: { type: 'server', id: null, name: null },
    action,
    target: null,
    source_ip: null,
    result: 'ok',
    request_id: null,
    details: { diff: [], params: {} },
  };
}

function quotedCodes(text: string, pattern: RegExp): string[] {
  return [...text.matchAll(pattern)].flatMap((match) => (match[1] === undefined ? [] : [match[1]]));
}

function documentedCodes(): string[] {
  const text = readFileSync(join(ROOT, '../docs/design/ADMIN-API.md'), 'utf8');
  const start = text.indexOf(CODES_MARKER);
  const end = text.indexOf('\n- ', start);
  expect(start).toBeGreaterThan(-1);
  expect(end).toBeGreaterThan(start);
  return quotedCodes(text.slice(start + CODES_MARKER.length, end), /`([^`]+)`/g);
}

describe('audit action labels', () => {
  it('know every action code the admin API documents for stage 1', () => {
    const codes = documentedCodes();
    expect(codes).toContain('password_reset');
    expect(codes.filter((code) => !isKnownAuditAction(code))).toEqual([]);
  });

  it('know every action code the mock server records', () => {
    const sources = ['src/api/mock/MockAdminApi.ts', 'src/api/mock/seed.ts'].map((path) =>
      readFileSync(join(ROOT, path), 'utf8'),
    );
    const codes = sources.flatMap((text) => quotedCodes(text, /action: '([^']+)'/g));
    expect(codes).toContain('password_reset');
    expect(codes.filter((code) => !isKnownAuditAction(code))).toEqual([]);
  });

  it('show the server password reset code as a password reset', () => {
    expect(auditActionLabel(entry('password_reset'))).toBe('Reset password');
  });

  it('show the picture actions the server audits', () => {
    expect(auditActionLabel(entry('user.avatar_set'))).toBe('Set user picture');
    expect(auditActionLabel(entry('user.avatar_cleared'))).toBe('Removed user picture');
  });

  it('show an undocumented code as another event', () => {
    expect(auditActionLabel(entry('user.password_reset'))).toBe('Other event');
    expect(auditActionLabel(entry('toString'))).toBe('Other event');
  });
});

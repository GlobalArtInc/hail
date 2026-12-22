import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { parseCommandError } from './contract';
import { parseIncomingMessage, parseStreamMessage } from './wire';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');

type Json = Record<string, unknown>;

function fixture(name: string): Json {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8')) as Json;
}

function edited(name: string, edit: (message: Json) => void): Json {
  const message = fixture(name);
  edit(message);
  return message;
}

function part(message: Json, key: string): Json {
  return message[key] as Json;
}

describe('stream message parser', () => {
  it('reads every wire fixture of the client', () => {
    const first = parseStreamMessage(fixture('snapshot-first-run'));
    expect(first).toMatchObject({ type: 'snapshot', rev: 1 });
    expect(first?.type === 'snapshot' && first.state.secretStore).toEqual({
      backend: 'ephemeral',
      reason: 'missing_entitlement',
    });
    const signedIn = parseStreamMessage(fixture('snapshot-signed-in'));
    expect(signedIn?.type === 'snapshot' && signedIn.state.accounts.length).toBe(4);
    const accounts = parseStreamMessage(fixture('slice-accounts'));
    expect(accounts).toMatchObject({ type: 'slice', rev: 13 });
    expect(accounts?.type === 'slice' && accounts.patch.accounts?.[1]?.manual?.port).toBe(5061);
    const signIn = parseStreamMessage(fixture('slice-sign-in'));
    expect(signIn?.type === 'slice' && signIn.patch.signIn?.challenge?.fields.length).toBe(4);
    const calls = parseStreamMessage(fixture('slice-calls'));
    expect(calls).toMatchObject({ type: 'slice', rev: 15 });
    expect(calls?.type === 'slice' && calls.patch.calls?.length).toBe(2);
  });

  it('reads the seconds left of a locked step only from 1 to 300 and a timed-out wait', () => {
    const locked = parseStreamMessage(fixture('slice-sign-in-locked'));
    expect(locked?.type === 'slice' && locked.patch.signIn?.retryAfterSecs).toBe(42);
    const timedOut = parseStreamMessage(fixture('slice-sign-in-timed-out'));
    expect(timedOut?.type === 'slice' && timedOut.patch.signIn).toMatchObject({
      failure: 'timed_out',
      retryAfterSecs: null,
    });
    const withSeconds = (seconds: unknown) =>
      parseStreamMessage(
        edited('slice-sign-in-locked', (slice) => {
          part(slice, 'value').retryAfterSecs = seconds;
        }),
      );
    for (const seconds of [1, 300]) {
      const parsed = withSeconds(seconds);
      expect(parsed?.type === 'slice' && parsed.patch.signIn?.retryAfterSecs).toBe(seconds);
    }
    for (const seconds of [0, -1, 301, 1.5, '42', null]) {
      expect(withSeconds(seconds)).toBeNull();
    }
  });

  it('reads the view_only manual policy and refuses an unknown one', () => {
    expect(parseStreamMessage(fixture('slice-manual-policy-view-only'))).toEqual({
      type: 'slice',
      rev: 20,
      patch: { manualPolicy: 'view_only' },
    });
    const unknown = edited('slice-manual-policy-view-only', (slice) => {
      slice.value = 'view-only';
    });
    expect(parseStreamMessage(unknown)).toBeNull();
  });

  it('knows every error code of the client', () => {
    const codes = JSON.parse(
      readFileSync(join(FIXTURES, 'error-codes.json'), 'utf8'),
    ) as readonly unknown[];
    expect(codes.length).toBeGreaterThan(10);
    for (const code of codes) {
      expect(parseCommandError(code)).toBe(code);
    }
    expect(parseCommandError('not allowed by ACL')).toBeNull();
  });

  it('ignores fields it does not know', () => {
    const message = edited('snapshot-signed-in', (snapshot) => {
      snapshot.trace = 'abc';
      part(part(snapshot, 'state'), 'session').extra = { nested: true };
      part(part(snapshot, 'state'), 'audio').level = 3;
    });
    expect(parseStreamMessage(message)).toMatchObject({ type: 'snapshot', rev: 12 });
  });

  it('reads the registration failure of an account and tolerates a missing or odd one', () => {
    const failureOf = (edit: (account: Json) => void) => {
      const parsed = parseStreamMessage(
        edited('slice-accounts', (slice) => {
          edit((slice.value as Json[])[3] ?? {});
        }),
      );
      return parsed?.type === 'slice' ? parsed.patch.accounts?.[3]?.registrationFailure : undefined;
    };
    expect(failureOf(() => undefined)).toEqual({
      reason: 'forbidden',
      status: 403,
      text: '403 Forbidden',
    });
    expect(
      failureOf((account) => {
        delete account.registrationFailure;
      }),
    ).toBeNull();
    expect(
      failureOf((account) => {
        account.registrationFailure = { reason: 'teapot', status: 418, text: 'I am a teapot' };
      }),
    ).toEqual({ reason: 'other', status: 418, text: 'I am a teapot' });
    expect(
      failureOf((account) => {
        account.registrationFailure = { reason: 'limit', status: '403', text: 7 };
      }),
    ).toEqual({ reason: 'limit', status: null, text: null });
    for (const malformed of ['403 Forbidden', 403, [1, 2], true]) {
      expect(
        failureOf((account) => {
          account.registrationFailure = malformed;
        }),
      ).toBeNull();
    }
    expect(
      failureOf((account) => {
        account.registrationFailure = null;
      }),
    ).toBeNull();
    expect(
      failureOf((account) => {
        account.registrationFailure = { reason: 'limit', status: 403, text: '403 Forbidden' };
      }),
    ).toEqual({ reason: 'limit', status: 403, text: '403 Forbidden' });
  });

  it('refuses a message that lacks a required field or has a wrong value', () => {
    const broken = [
      edited('snapshot-first-run', (snapshot) => {
        delete part(snapshot, 'state').secretStore;
      }),
      edited('snapshot-first-run', (snapshot) => {
        delete part(part(snapshot, 'state'), 'core').dataDirReady;
      }),
      edited('snapshot-first-run', (snapshot) => {
        part(part(snapshot, 'state'), 'session').kind = 'admin';
      }),
      edited('snapshot-first-run', (snapshot) => {
        part(snapshot, 'state').accounts = {};
      }),
      edited('snapshot-first-run', (snapshot) => {
        snapshot.rev = -1;
      }),
      edited('snapshot-first-run', (snapshot) => {
        snapshot.rev = '2';
      }),
      edited('slice-accounts', (slice) => {
        delete (slice.value as Json[])[0]?.locked;
      }),
      edited('slice-sign-in', (slice) => {
        part(slice, 'value').step = 'otp';
      }),
      { type: 'event', rev: 3 },
      { type: 'slice', rev: 3 },
      null,
      'snapshot',
    ];
    for (const message of broken) {
      expect(parseStreamMessage(message)).toBeNull();
    }
  });

  it('accepts a part it does not use yet without changing anything', () => {
    expect(parseStreamMessage({ type: 'slice', rev: 9, slice: 'favourites', value: [1] })).toEqual({
      type: 'slice',
      rev: 9,
      patch: {},
    });
    expect(parseStreamMessage({ type: 'slice', rev: 9, slice: 'toString', value: null })).toEqual({
      type: 'slice',
      rev: 9,
      patch: {},
    });
    expect(parseStreamMessage({ type: 'notice', rev: 10, notice: { kind: 'call_ended' } })).toEqual(
      { type: 'notice', rev: 10 },
    );
  });

  it('reads the incoming channel and nothing else from it', () => {
    const call = { callId: '4', name: null, number: '201', accountLabel: 'Office', waiting: false };
    expect(parseIncomingMessage({ type: 'incoming', rev: 5, calls: [call] })).toEqual({
      type: 'incoming',
      rev: 5,
      calls: [call],
    });
    expect(parseIncomingMessage({ type: 'incoming', rev: 5, calls: [{ callId: '4' }] })).toBeNull();
    expect(parseIncomingMessage(fixture('snapshot-first-run'))).toBeNull();
  });
});

describe('last call failure', () => {
  const FAILURE = {
    seq: 3,
    peer: 'sip:404@pbx.example.org',
    accountId: 'line-1',
    reason: 'rejected',
    status: 404,
  };

  function stateOf(edit: (state: Json) => void): ReturnType<typeof parseStreamMessage> {
    return parseStreamMessage(
      edited('snapshot-first-run', (snapshot) => {
        edit(part(snapshot, 'state'));
      }),
    );
  }

  it('reads the pinned failure of a snapshot, a slice and a cleared slice', () => {
    const snapshot = parseStreamMessage(fixture('snapshot-signed-in'));
    expect(snapshot?.type === 'snapshot' && snapshot.state.lastCallFailure).toEqual(FAILURE);
    const first = parseStreamMessage(fixture('snapshot-first-run'));
    expect(first?.type === 'snapshot' && first.state.lastCallFailure).toBeNull();
    const slice = parseStreamMessage(fixture('slice-last-call-failure'));
    expect(slice?.type === 'slice' && slice.patch.lastCallFailure).toEqual({
      seq: 4,
      peer: 'sip:201@pbx.example.org',
      accountId: 'line-1',
      reason: 'no_answer',
      status: null,
    });
    const cleared = parseStreamMessage(fixture('slice-last-call-failure-cleared'));
    expect(cleared).toMatchObject({ type: 'slice', patch: { lastCallFailure: null } });
  });

  it('takes a missing field as no failure', () => {
    const parsed = stateOf((state) => {
      delete state.lastCallFailure;
    });
    expect(parsed?.type === 'snapshot' && parsed.state.lastCallFailure).toBeNull();
    expect(parseStreamMessage({ type: 'slice', rev: 9, slice: 'lastCallFailure' })).toMatchObject({
      patch: { lastCallFailure: null },
    });
  });

  it('refuses a failure with a wrong type or value', () => {
    const wrong: readonly Json[] = [
      { ...FAILURE, seq: '3' },
      { ...FAILURE, seq: -1 },
      { ...FAILURE, peer: 7 },
      { ...FAILURE, reason: 'cancelled' },
      { ...FAILURE, status: 200 },
      { ...FAILURE, status: '404' },
      { ...FAILURE, status: undefined },
      'failed',
      [],
    ] as readonly Json[];
    for (const value of wrong) {
      const parsed = stateOf((state) => {
        state.lastCallFailure = value;
      });
      expect(parsed, JSON.stringify(value)).toBeNull();
    }
  });
});

describe('user', () => {
  it('reads the pinned user of a snapshot, a slice and a cleared slice', () => {
    const snapshot = parseStreamMessage(fixture('snapshot-signed-in'));
    expect(snapshot?.type === 'snapshot' && snapshot.state.user).toEqual({
      name: 'Alice Example',
      email: 'alice@example.org',
      id: '0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e',
      avatar: 'h0123456789abcdef',
    });
    const first = parseStreamMessage(fixture('snapshot-first-run'));
    expect(first?.type === 'snapshot' && first.state.user).toBeNull();
    const slice = parseStreamMessage(fixture('slice-user'));
    expect(slice?.type === 'slice' && slice.patch.user).toEqual({
      name: 'Alice Example',
      email: 'alice@example.org',
      id: '0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e',
      avatar: 'h0123456789abcdef',
    });
    const cleared = parseStreamMessage(fixture('slice-user-cleared'));
    expect(cleared).toMatchObject({ type: 'slice', patch: { user: null } });
  });

  it('reads a user from a core without picture fields as having no id and no picture', () => {
    for (const absent of [{}, { id: null, avatar: null }]) {
      const parsed = parseStreamMessage(
        edited('slice-user', (slice) => {
          slice.value = { name: 'Alice Example', email: 'alice@example.org', ...absent };
        }),
      );
      expect(parsed?.type === 'slice' && parsed.patch.user, JSON.stringify(absent)).toEqual({
        name: 'Alice Example',
        email: 'alice@example.org',
        id: null,
        avatar: null,
      });
    }
  });

  it('takes a missing user as unknown and refuses a user of the wrong shape', () => {
    const without = parseStreamMessage(
      edited('snapshot-first-run', (snapshot) => {
        delete part(snapshot, 'state').user;
      }),
    );
    expect(without?.type === 'snapshot' && without.state.user).toBeNull();
    for (const value of [
      { name: 'Alice' },
      { name: 1, email: 'a@b.c' },
      { name: 'Alice', email: 'a@b.c', avatar: 7 },
      { name: 'Alice', email: 'a@b.c', id: ['u1'] },
      'alice',
      [],
    ]) {
      const parsed = parseStreamMessage(
        edited('snapshot-first-run', (snapshot) => {
          part(snapshot, 'state').user = value;
        }),
      );
      expect(parsed, JSON.stringify(value)).toBeNull();
    }
  });
});

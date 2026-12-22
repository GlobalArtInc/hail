import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { emptySnapshot } from '../snapshot';
import { applyWire } from './state';
import { parseStreamMessage } from './wire';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');

interface SnapshotFile {
  readonly state: Record<string, unknown>;
}

function signedIn() {
  const message = parseStreamMessage(
    JSON.parse(readFileSync(join(FIXTURES, 'snapshot-signed-in.json'), 'utf8')),
  );
  if (message?.type !== 'snapshot') {
    throw new Error('the fixture is not a snapshot');
  }
  return applyWire(emptySnapshot(), message.state, 0);
}

describe('settings state from the wire', () => {
  it('carries the details of a manual account and none for a provisioned one', () => {
    const [provisioned, manual, hidden] = signedIn().accounts;
    expect(provisioned?.manual).toBeNull();
    expect(provisioned?.kind).toBe('provisioned');
    expect(manual?.manual).toEqual({
      displayName: 'Alice',
      username: 'alice',
      authUser: null,
      domain: 'home.example',
      port: 5061,
      transport: 'tls',
      encryption: 'required',
    });
    expect(hidden?.status).toBe('off-by-policy');
    expect(hidden?.manual).toBeNull();
  });

  it('carries the registration failure of a failed account and none of the others', () => {
    const accounts = signedIn().accounts;
    expect(accounts[3]?.registrationFailure).toEqual({
      reason: 'forbidden',
      status: 403,
      text: '403 Forbidden',
    });
    expect(accounts.slice(0, 3).map((account) => account.registrationFailure)).toEqual([
      null,
      null,
      null,
    ]);
  });

  it('tells the view only manual policy from deny', () => {
    const message = parseStreamMessage(
      JSON.parse(readFileSync(join(FIXTURES, 'snapshot-signed-in.json'), 'utf8')),
    );
    if (message?.type !== 'snapshot') {
      throw new Error('the fixture is not a snapshot');
    }
    const settings = (policy: 'allow' | 'deny' | 'view_only') =>
      applyWire(emptySnapshot(), { ...message.state, manualPolicy: policy }, 0).settings;
    expect(settings('view_only')).toMatchObject({
      personalAccountsAllowed: true,
      personalAccountsViewOnly: true,
    });
    expect(settings('deny')).toMatchObject({
      personalAccountsAllowed: false,
      personalAccountsViewOnly: false,
    });
    expect(settings('allow')).toMatchObject({
      personalAccountsAllowed: true,
      personalAccountsViewOnly: false,
    });
  });

  it('keeps the chosen device of each role apart from the active one', () => {
    const { audio } = signedIn();
    expect(audio.available).toBe(true);
    expect([audio.inputChoice, audio.outputChoice, audio.ringerChoice]).toEqual([
      'default',
      'speakers',
      'default',
    ]);
    expect([audio.inputId, audio.outputId, audio.ringerId]).toEqual(['mic', 'speakers', '']);
  });
});

describe('session and provisioning from the wire', () => {
  it('names the signed-in person from the user and the server from the session', () => {
    expect(signedIn().user).toEqual({
      name: 'Alice Example',
      email: 'alice@example.org',
      server: 'hail.example.org',
      organisation: 'Example Org',
      id: '0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e',
      avatar: 'h0123456789abcdef',
    });
  });

  it('leaves the person unknown while the wire has no user', () => {
    const message = JSON.parse(
      readFileSync(join(FIXTURES, 'snapshot-signed-in.json'), 'utf8'),
    ) as SnapshotFile;
    message.state.user = null;
    const parsed = parseStreamMessage(message);
    if (parsed?.type !== 'snapshot') {
      throw new Error('the edited fixture is not a snapshot');
    }
    expect(applyWire(emptySnapshot(), parsed.state, 0).user).toEqual({
      name: '',
      email: '',
      server: 'hail.example.org',
      organisation: 'Example Org',
      id: null,
      avatar: null,
    });
  });

  it('counts the provisioned accounts for the setup screen', () => {
    const { signIn } = signedIn();
    expect(signIn.acceptedAccounts).toBe(2);
    expect(signIn.provisioningDone).toBe(2);
    expect(signedIn().signIn.displayName).toBeNull();
  });
});

describe('call failure from the wire', () => {
  it('maps the failure of the wire onto the snapshot and none onto null', () => {
    expect(signedIn().callFailure).toEqual({
      seq: 3,
      number: 'sip:404@pbx.example.org',
      accountId: 'line-1',
      reason: 'rejected',
      status: 404,
    });
    const first = parseStreamMessage(
      JSON.parse(readFileSync(join(FIXTURES, 'snapshot-first-run.json'), 'utf8')),
    );
    if (first?.type !== 'snapshot') {
      throw new Error('the fixture is not a snapshot');
    }
    expect(applyWire(emptySnapshot(), first.state, 0).callFailure).toBeNull();
  });

  it('writes the no answer reason with a dash and keeps a missing status null', () => {
    const slice = parseStreamMessage(
      JSON.parse(readFileSync(join(FIXTURES, 'slice-last-call-failure.json'), 'utf8')),
    );
    const snapshot = parseStreamMessage(
      JSON.parse(readFileSync(join(FIXTURES, 'snapshot-signed-in.json'), 'utf8')),
    );
    if (slice?.type !== 'slice' || snapshot?.type !== 'snapshot') {
      throw new Error('the fixtures are not a slice and a snapshot');
    }
    const applied = applyWire(emptySnapshot(), { ...snapshot.state, ...slice.patch }, 0);
    expect(applied.callFailure).toEqual({
      seq: 4,
      number: 'sip:201@pbx.example.org',
      accountId: 'line-1',
      reason: 'no-answer',
      status: null,
    });
  });
});

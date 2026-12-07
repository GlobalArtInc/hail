import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { emptySnapshot } from '../snapshot';
import { applyWire } from './state';
import { parseStreamMessage } from './wire';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');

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
  it('names the signed-in server from the session and leaves the person unknown', () => {
    expect(signedIn().user).toEqual({
      name: '',
      email: '',
      server: 'hail.example.org',
      organisation: 'Example Org',
    });
  });

  it('counts the provisioned accounts for the setup screen', () => {
    const { signIn } = signedIn();
    expect(signIn.acceptedAccounts).toBe(1);
    expect(signIn.provisioningDone).toBe(2);
    expect(signedIn().signIn.displayName).toBeNull();
  });
});

import { describe, expect, it } from 'vitest';
import type { PersonalAccountDraft } from '../types';
import { selectAudio } from './audio';
import { AUDIO, PERSONAL } from './fixtures';
import { MockBackend } from './MockBackend';
import { createPersonal, updatePersonal } from './personal';

const DRAFT: PersonalAccountDraft = {
  label: null,
  displayName: null,
  username: 'bob',
  authUser: null,
  domain: 'pbx.example',
  port: null,
  transport: 'tcp',
  encryption: 'optional',
  password: 'pw-1',
};

describe('mock personal accounts', () => {
  it('needs a password to create and keeps the account without one on update', () => {
    expect(createPersonal('a1', { ...DRAFT, password: '' }, 0)).toBeNull();
    const created = createPersonal('a1', DRAFT, 0);
    expect(created?.address).toBe('bob@pbx.example');
    expect(created?.label).toBe('pbx.example');
    expect(created?.manual?.transport).toBe('tcp');
    const changed = updatePersonal(PERSONAL, { ...DRAFT, label: 'Office', password: '' });
    expect(changed?.id).toBe(PERSONAL.id);
    expect(changed?.label).toBe('Office');
    expect(updatePersonal(PERSONAL, { ...DRAFT, domain: '' })).toBeNull();
  });

  it('updates only a personal account of the mock backend', () => {
    const backend = new MockBackend('ready');
    backend.actions.updatePersonalAccount(PERSONAL.id, { ...DRAFT, label: 'Office' });
    const accounts = backend.getSnapshot().accounts;
    expect(accounts.find((account) => account.id === PERSONAL.id)?.label).toBe('Office');
    const provisioned = accounts.find((account) => account.kind === 'provisioned');
    backend.actions.updatePersonalAccount(provisioned?.id ?? '', DRAFT);
    expect(backend.getSnapshot().error?.code).toBe('invalid-account');
  });

  it('selects the system default apart from a named device', () => {
    const ringer = selectAudio(AUDIO, 'ringer', 'default');
    expect([ringer.ringerChoice, ringer.ringerId]).toEqual(['default', 'out-evolve']);
    const input = selectAudio(AUDIO, 'input', 'in-evolve');
    expect([input.inputChoice, input.inputId]).toEqual(['in-evolve', 'in-evolve']);
    expect(input.ringerChoice).toBe(AUDIO.ringerChoice);
  });
});

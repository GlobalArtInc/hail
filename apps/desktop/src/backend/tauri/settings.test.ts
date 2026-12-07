import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BackendError, PersonalAccountDraft } from '../types';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));

import { settingsActions } from './settings';
import type { SettingsActions } from './settings';

const PASSWORD = 'manual-pass-3303';

const DRAFT: PersonalAccountDraft = {
  label: 'Home PBX',
  displayName: '',
  username: 'alice',
  authUser: null,
  domain: 'pbx.example',
  port: 5061,
  transport: 'udp',
  encryption: 'off',
  password: PASSWORD,
};

const INPUT = {
  label: 'Home PBX',
  displayName: null,
  username: 'alice',
  authUser: null,
  domain: 'pbx.example',
  port: 5061,
  transport: 'udp',
  srtp: 'off',
};

interface Harness {
  readonly errors: BackendError[];
  readonly actions: SettingsActions;
}

function setup(): Harness {
  const errors: BackendError[] = [];
  return {
    errors,
    actions: settingsActions((error) => {
      errors.push(error);
    }),
  };
}

describe('settings actions over the bridge', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.invoke.mockResolvedValue(null);
  });

  it('creates with the password and updates without one when the field is empty', () => {
    const { actions } = setup();
    actions.addPersonalAccount(DRAFT);
    actions.updatePersonalAccount('a1', { ...DRAFT, password: '' });
    actions.updatePersonalAccount('a1', { ...DRAFT, password: 'new-pass-4404' });
    expect(bridge.invoke.mock.calls).toEqual([
      ['manual_create', { ...INPUT, password: PASSWORD }],
      ['manual_update', { id: 'a1', input: INPUT }],
      ['manual_update', { id: 'a1', input: { ...INPUT, password: 'new-pass-4404' } }],
    ]);
  });

  it('removes, retries and selects a device per role', () => {
    const { actions } = setup();
    actions.removeAccount('a1');
    actions.retryRegistration();
    actions.setAudioInput('default');
    actions.setAudioOutput('speakers');
    actions.setAudioRinger('headset');
    expect(bridge.invoke.mock.calls).toEqual([
      ['manual_delete', { id: 'a1' }],
      ['accounts_retry', undefined],
      ['audio_select', { role: 'capture', device: 'default' }],
      ['audio_select', { role: 'playback', device: 'speakers' }],
      ['audio_select', { role: 'ring', device: 'headset' }],
    ]);
  });

  it('reports every refusal visibly and never with the password', async () => {
    const { actions, errors } = setup();
    for (const code of ['invalid_argument', 'refused', 'not_found', `oops ${PASSWORD}`]) {
      bridge.invoke.mockRejectedValueOnce(code);
      actions.addPersonalAccount(DRAFT);
    }
    bridge.invoke.mockRejectedValueOnce('not_found');
    actions.setAudioRinger('gone');
    await vi.waitFor(() => {
      expect(errors).toHaveLength(5);
    });
    expect(errors).toEqual([
      { code: 'invalid-account', detail: null },
      { code: 'personal-accounts-off', detail: null },
      { code: 'core-failed', detail: 'not_found' },
      { code: 'core-failed', detail: 'failed' },
      { code: 'core-failed', detail: 'not_found' },
    ]);
    expect(JSON.stringify(errors)).not.toContain(PASSWORD);
  });
});

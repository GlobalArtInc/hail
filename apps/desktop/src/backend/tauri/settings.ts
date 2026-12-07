import { invoke } from '@tauri-apps/api/core';
import type { BackendActions, BackendError, PersonalAccountDraft } from '../types';
import { parseCommandError } from './contract';
import type { CommandErrorCode, ManualInputArgs, RequestCommand, WireAudioRole } from './contract';

export type SettingsActionName =
  | 'retryRegistration'
  | 'addPersonalAccount'
  | 'updatePersonalAccount'
  | 'removeAccount'
  | 'setAudioInput'
  | 'setAudioOutput'
  | 'setAudioRinger';

export type SettingsActions = Pick<BackendActions, SettingsActionName>;
export type ReportError = (error: BackendError) => void;

type Failure = (code: CommandErrorCode) => BackendError;
type Args = Readonly<Record<string, unknown>>;

function optional(value: string | null): string | null {
  return value === null || value === '' ? null : value;
}

function manualInput(draft: PersonalAccountDraft): ManualInputArgs {
  return {
    label: optional(draft.label),
    displayName: optional(draft.displayName),
    username: draft.username,
    authUser: optional(draft.authUser),
    domain: draft.domain,
    port: draft.port,
    transport: draft.transport,
    srtp: draft.encryption,
  };
}

function accountFailure(code: CommandErrorCode): BackendError {
  switch (code) {
    case 'invalid_argument':
      return { code: 'invalid-account', detail: null };
    case 'refused':
      return { code: 'personal-accounts-off', detail: null };
    default:
      return { code: 'core-failed', detail: code };
  }
}

function commandFailure(code: CommandErrorCode): BackendError {
  return { code: 'core-failed', detail: code };
}

export function settingsActions(report: ReportError): SettingsActions {
  const run = (command: RequestCommand, args: Args | undefined, failure: Failure) => {
    (args === undefined ? invoke<unknown>(command) : invoke<unknown>(command, args)).then(
      () => undefined,
      (error: unknown) => {
        report(failure(parseCommandError(error) ?? 'failed'));
      },
    );
  };
  const select = (role: WireAudioRole) => (device: string) => {
    run('audio_select', { role, device }, commandFailure);
  };
  return {
    retryRegistration: () => {
      run('accounts_retry', undefined, commandFailure);
    },
    addPersonalAccount: (draft) => {
      run('manual_create', { ...manualInput(draft), password: draft.password }, accountFailure);
    },
    updatePersonalAccount: (accountId, draft) => {
      const input =
        draft.password === ''
          ? manualInput(draft)
          : { ...manualInput(draft), password: draft.password };
      run('manual_update', { id: accountId, input }, accountFailure);
    },
    removeAccount: (accountId) => {
      run('manual_delete', { id: accountId }, accountFailure);
    },
    setAudioInput: select('capture'),
    setAudioOutput: select('playback'),
    setAudioRinger: select('ring'),
  };
}

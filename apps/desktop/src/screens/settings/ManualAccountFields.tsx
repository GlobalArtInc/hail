import { useId } from 'react';
import type { EncryptionMode, TransportKind } from '../../backend/types';
import { SecretField, Select, TextField } from '../../design';
import type { SelectOption } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import type { ManualFormValues, ManualProblems } from './manualDraft';

interface ManualAccountFieldsProps {
  readonly values: ManualFormValues;
  readonly problems: ManualProblems | null;
  readonly editing: boolean;
  readonly row: boolean;
  readonly collapse: boolean;
  readonly disabled?: boolean | undefined;
  readonly onChange: (values: ManualFormValues) => void;
}

interface ChoiceFieldProps {
  readonly label: string;
  readonly row: boolean;
  readonly value: string;
  readonly options: readonly SelectOption[];
  readonly disabled: boolean;
  readonly onChange: (value: string) => void;
}

const TRANSPORTS: readonly TransportKind[] = ['auto', 'tls', 'tcp', 'udp'];
const ENCRYPTIONS: readonly EncryptionMode[] = ['required', 'optional', 'off'];

const TRANSPORT_KEYS: Readonly<Record<TransportKind, TranslationKey>> = {
  auto: 'app.transport.auto',
  tls: 'app.transport.tls',
  tcp: 'app.transport.tcp',
  udp: 'app.transport.udp',
};

const ENCRYPTION_KEYS: Readonly<Record<EncryptionMode, TranslationKey>> = {
  required: 'app.srtp.required',
  optional: 'app.srtp.optional',
  off: 'app.srtp.off',
};

function ChoiceField({ label, row, value, options, disabled, onChange }: ChoiceFieldProps) {
  const id = useId();
  const select = (
    <Select id={id} value={value} options={options} disabled={disabled} onChange={onChange} />
  );
  if (row) {
    return (
      <>
        <label className="label" htmlFor={id}>
          {label}
        </label>
        <span>{select}</span>
      </>
    );
  }
  return (
    <div className="field">
      <label className="label" htmlFor={id}>
        {label}
      </label>
      {select}
    </div>
  );
}

function isTransport(value: string): value is TransportKind {
  return TRANSPORTS.some((transport) => transport === value);
}

function isEncryption(value: string): value is EncryptionMode {
  return ENCRYPTIONS.some((encryption) => encryption === value);
}

export function ManualAccountFields({
  values,
  problems,
  editing,
  row,
  collapse,
  disabled = false,
  onChange,
}: ManualAccountFieldsProps) {
  const t = useT();
  const set = (patch: Partial<ManualFormValues>) => {
    onChange({ ...values, ...patch });
  };
  let passwordError: string | undefined;
  if (problems?.password === 'required') {
    passwordError = t('app.settings.accounts.password.required');
  } else if (problems?.password === 'server-changed') {
    passwordError = t('app.settings.accounts.password.server_changed');
  }
  const advanced = (
    <>
      <TextField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.display_name')}
        optionalLabel={t('app.optional')}
        autoComplete="off"
        value={values.displayName}
        onChange={(event) => {
          set({ displayName: event.target.value });
        }}
      />
      <TextField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.auth_user')}
        optionalLabel={t('app.optional')}
        mono
        autoComplete="off"
        placeholder={t('app.settings.accounts.auth_same')}
        value={values.authUser}
        onChange={(event) => {
          set({ authUser: event.target.value });
        }}
      />
      <TextField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.port')}
        optionalLabel={t('app.optional')}
        mono
        inputMode="numeric"
        autoComplete="off"
        value={values.port}
        error={problems?.port === true ? t('app.settings.accounts.port.invalid') : undefined}
        onChange={(event) => {
          set({ port: event.target.value });
        }}
      />
      <ChoiceField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.transport')}
        value={values.transport}
        options={TRANSPORTS.map((transport) => ({
          value: transport,
          label: t(TRANSPORT_KEYS[transport]),
        }))}
        onChange={(value) => {
          if (isTransport(value)) {
            set({ transport: value });
          }
        }}
      />
      <ChoiceField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.encryption')}
        value={values.encryption}
        options={ENCRYPTIONS.map((encryption) => ({
          value: encryption,
          label: t(ENCRYPTION_KEYS[encryption]),
        }))}
        onChange={(value) => {
          if (isEncryption(value)) {
            set({ encryption: value });
          }
        }}
      />
    </>
  );
  return (
    <>
      <TextField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.label')}
        optionalLabel={t('app.optional')}
        autoComplete="off"
        value={values.label}
        onChange={(event) => {
          set({ label: event.target.value });
        }}
      />
      <TextField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.address')}
        mono
        data-autofocus={editing ? undefined : true}
        autoComplete="off"
        value={values.address}
        error={problems?.address === true ? t('app.settings.accounts.address.invalid') : undefined}
        onChange={(event) => {
          set({ address: event.target.value });
        }}
      />
      <SecretField
        row={row}
        disabled={disabled}
        label={t('app.settings.accounts.password')}
        hint={editing && !disabled ? t('app.settings.accounts.password.keep') : undefined}
        autoComplete="off"
        value={values.password}
        error={passwordError}
        onChange={(event) => {
          set({ password: event.target.value });
        }}
      />
      {collapse ? (
        <details open={problems?.port === true ? true : undefined}>
          <summary className="hint">{t('app.settings.accounts.advanced')}</summary>
          <div className="stack">{advanced}</div>
        </details>
      ) : (
        advanced
      )}
    </>
  );
}

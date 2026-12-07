import { useState } from 'react';
import type { SyntheticEvent } from 'react';
import { useActions } from '../../backend/react';
import type { ChallengeField, SignInState } from '../../backend/types';
import { Banner, Button, Chip, Logo, SecretField, TextField } from '../../design';
import { useT } from '../../i18n/react';

interface ChallengeFormProps {
  readonly signIn: SignInState;
}

interface ChallengeInputProps {
  readonly field: ChallengeField;
  readonly value: string;
  readonly invalid: boolean;
  readonly autoFocus: boolean;
  readonly onChange: (value: string) => void;
}

function withoutSecrets(
  values: Readonly<Record<string, string>>,
  fields: readonly ChallengeField[],
): Readonly<Record<string, string>> {
  const secret = new Set(
    fields.filter((field) => field.kind === 'secret').map((field) => field.name),
  );
  return Object.fromEntries(Object.entries(values).filter(([name]) => !secret.has(name)));
}

function ChallengeInput({ field, value, invalid, autoFocus, onChange }: ChallengeInputProps) {
  if (field.kind === 'secret') {
    return (
      <SecretField
        label={field.label}
        value={value}
        invalid={invalid}
        autoFocus={autoFocus}
        autoComplete={field.name === 'password' ? 'current-password' : 'new-password'}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
    );
  }
  return (
    <TextField
      label={field.label}
      value={value}
      large={field.kind === 'code'}
      autoFocus={autoFocus}
      inputMode={field.kind === 'code' ? 'numeric' : undefined}
      autoComplete={field.kind === 'code' ? 'one-time-code' : 'username'}
      onChange={(event) => {
        onChange(event.target.value);
      }}
    />
  );
}

export function ChallengeForm({ signIn }: ChallengeFormProps) {
  const t = useT();
  const actions = useActions();
  const [values, setValues] = useState<Readonly<Record<string, string>>>({});
  const fields = signIn.challenge?.fields ?? [];
  const intro = signIn.challenge?.intro ?? null;
  const failed = signIn.step === 'challenge-error' || signIn.step === 'locked';
  const continuing = signIn.step === 'change' || signIn.step === 'otp';
  const submit = (event: SyntheticEvent<HTMLFormElement>) => {
    event.preventDefault();
    actions.submitChallenge(values);
    setValues((current) => withoutSecrets(current, fields));
  };
  return (
    <>
      <div className="signin-head">
        <Logo />
        <span className="domain-chip">
          <Chip icon="lock">
            <span className="mono">{signIn.domain ?? ''}</span>
          </Chip>
        </span>
        <h1>{t('app.signin.methods.title', { org: signIn.organisation ?? '' })}</h1>
        {intro === null ? null : <p>{intro}</p>}
      </div>
      {failed && signIn.serverMessage !== null ? (
        <Banner
          tone="danger"
          icon={signIn.step === 'locked' ? 'lock' : 'circle-alert'}
          role="alert"
          title={signIn.step === 'locked' ? t('app.signin.denied') : undefined}
        >
          {signIn.serverMessage}
        </Banner>
      ) : null}
      <form onSubmit={submit}>
        {fields.map((field, index) => (
          <ChallengeInput
            key={field.name}
            field={field}
            value={values[field.name] ?? ''}
            invalid={signIn.step === 'challenge-error' && field.kind === 'secret'}
            autoFocus={
              index === 0 || (signIn.step === 'challenge-error' && field.kind === 'secret')
            }
            onChange={(value) => {
              setValues((current) => ({ ...current, [field.name]: value }));
            }}
          />
        ))}
        <Button variant="primary" size="lg" wide type="submit">
          {continuing ? t('app.signin.next') : t('app.signin.submit')}
        </Button>
      </form>
      {signIn.step === 'otp' ? (
        <p className="hint hint-center">{t('app.signin.otp_note')}</p>
      ) : continuing ? null : (
        <p className="hint hint-center">{t('app.signin.fields_from_server')}</p>
      )}
      {continuing ? null : (
        <Button
          variant="ghost"
          wide
          icon="arrow-left"
          onClick={() => {
            actions.signInRestart();
          }}
        >
          {t('app.signin.other_server')}
        </Button>
      )}
    </>
  );
}

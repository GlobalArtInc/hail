import { useEffect, useRef, useState } from 'react';
import type { SyntheticEvent } from 'react';
import { useActions } from '../../backend/react';
import type { ChallengeField, SignInState } from '../../backend/types';
import { Banner, Button, Logo, SecretField, TextField } from '../../design';
import { useT } from '../../i18n/react';
import { ChoiceField } from './ChoiceField';
import { DomainChip } from './DomainChip';
import { FailureBanner } from './FailureBanner';
import { useBlocked } from './useBlocked';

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

type Values = Readonly<Record<string, string>>;

function kept(field: ChallengeField): boolean {
  return field.kind === 'text' || field.kind === 'choice';
}

function withoutSecrets(values: Values, fields: readonly ChallengeField[]): Values {
  const keep = new Set(fields.filter(kept).map((field) => field.name));
  return Object.fromEntries(Object.entries(values).filter(([name]) => keep.has(name)));
}

function answered(values: Values): Values {
  return Object.fromEntries(Object.entries(values).filter(([, value]) => value !== ''));
}

function complete(values: Values, fields: readonly ChallengeField[]): boolean {
  return fields.every((field) => !field.required || (values[field.name] ?? '') !== '');
}

function focusTarget(form: HTMLFormElement): HTMLElement | null {
  return (
    form.querySelector<HTMLElement>('[aria-invalid="true"]') ??
    form.querySelector<HTMLElement>('input, select')
  );
}

function useFocusAfterBlock(blocked: boolean) {
  const form = useRef<HTMLFormElement>(null);
  const wasBlocked = useRef(blocked);
  useEffect(() => {
    const element = form.current;
    const active = document.activeElement;
    const lost = active === null || active === document.body || element?.contains(active) === true;
    if (wasBlocked.current && !blocked && element !== null && lost) {
      focusTarget(element)?.focus();
    }
    wasBlocked.current = blocked;
  }, [blocked]);
  return form;
}

function ChallengeInput({ field, value, invalid, autoFocus, onChange }: ChallengeInputProps) {
  const t = useT();
  const optionalLabel = field.required ? undefined : t('app.optional');
  if (field.kind === 'choice') {
    return <ChoiceField field={field} value={value} onChange={onChange} />;
  }
  if (field.kind === 'secret') {
    return (
      <SecretField
        label={field.label}
        optionalLabel={optionalLabel}
        value={value}
        invalid={invalid}
        autoFocus={autoFocus}
        aria-required={field.required}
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
      optionalLabel={optionalLabel}
      value={value}
      large={field.kind === 'code'}
      autoFocus={autoFocus}
      aria-required={field.required}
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
  const { lock, blocked } = useBlocked(signIn);
  const form = useFocusAfterBlock(blocked);
  const [values, setValues] = useState<Values>({});
  const fields = signIn.challenge?.fields ?? [];
  const intro = signIn.challenge?.intro ?? null;
  const failed = signIn.step === 'challenge-error' || signIn.step === 'locked';
  const continuing = signIn.step === 'change' || signIn.step === 'otp';
  const ready = complete(values, fields);
  const submit = (event: SyntheticEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (blocked || !ready) {
      return;
    }
    actions.submitChallenge(answered(values));
    setValues((current) => withoutSecrets(current, fields));
  };
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.methods.title', { org: signIn.organisation ?? '' })}</h1>
        {intro === null ? null : <p>{intro}</p>}
      </div>
      {signIn.failure === null ? null : (
        <FailureBanner signIn={signIn} failure={signIn.failure} lock={lock} />
      )}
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
      <form ref={form} noValidate onSubmit={submit}>
        <fieldset className="form-body" disabled={blocked}>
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
          <Button
            variant="primary"
            size="lg"
            wide
            type="submit"
            disabled={!ready}
            busy={signIn.busy && !lock.locked}
          >
            {continuing ? t('app.signin.next') : t('app.signin.submit')}
          </Button>
        </fieldset>
      </form>
      {signIn.step === 'otp' ? (
        <p className="hint hint-center">{t('app.signin.otp_note')}</p>
      ) : continuing ? null : (
        <p className="hint hint-center">{t('app.signin.fields_from_server')}</p>
      )}
      {continuing ? null : (
        <>
          <Button
            variant="ghost"
            wide
            icon="arrow-left"
            onClick={() => {
              actions.signInBack();
            }}
          >
            {t('app.signin.back_methods')}
          </Button>
          <Button
            variant="ghost"
            wide
            onClick={() => {
              actions.signInRestart();
            }}
          >
            {t('app.signin.other_server')}
          </Button>
        </>
      )}
    </>
  );
}

function fieldKey(field: ChallengeField): readonly string[] {
  return [field.name, field.kind, ...(field.options ?? []).map((option) => option.value)];
}

export function challengeKey(signIn: SignInState): string {
  const challenge = signIn.challenge;
  if (challenge === null) {
    return '';
  }
  return JSON.stringify([challenge.stepId, challenge.fields.map(fieldKey)]);
}

import { useState } from 'react';
import type { SyntheticEvent } from 'react';
import { useActions } from '../../backend/react';
import type { SignInState } from '../../backend/types';
import { Button, Logo, TextField } from '../../design';
import { useT } from '../../i18n/react';
import { WithoutServer } from './Actions';
import { DomainChip } from './DomainChip';
import { FailureBanner } from './FailureBanner';
import { useBlocked } from './useBlocked';

interface AddressStepProps {
  readonly signIn: SignInState;
}

export function AddressStep({ signIn }: AddressStepProps) {
  const t = useT();
  const actions = useActions();
  const { lock, blocked } = useBlocked(signIn);
  const [address, setAddress] = useState(signIn.address);
  const resolving = signIn.step === 'resolving';
  const notFound = signIn.step === 'notfound';
  const domain = signIn.domain ?? '';
  const refused = signIn.failure === 'rejected' || signIn.failure === 'timed-out';
  const submit = (event: SyntheticEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (blocked || address.trim() === '') {
      return;
    }
    actions.submitAddress(address);
  };
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.title')}</h1>
        <p>{t('app.signin.subtitle')}</p>
      </div>
      {refused ? <FailureBanner signIn={signIn} failure={signIn.failure} lock={lock} /> : null}
      <form noValidate onSubmit={submit}>
        <TextField
          label={t('app.signin.address')}
          placeholder={t('app.signin.address.placeholder')}
          value={address}
          autoFocus
          autoComplete="username"
          readOnly={resolving}
          onChange={(event) => {
            setAddress(event.target.value);
          }}
          error={
            notFound ? (
              <span>
                {t('app.signin.notfound', { domain })}{' '}
                {t('app.signin.notfound.detail', {
                  url: `${domain}/.well-known/hail`,
                  srv: `_hail._tcp.${domain}`,
                })}
              </span>
            ) : undefined
          }
        />
        {resolving ? (
          <>
            <Button variant="primary" size="lg" wide busy disabled>
              {t('app.signin.looking_up', { domain: signIn.domain ?? address })}
            </Button>
            <Button
              variant="ghost"
              wide
              onClick={() => {
                actions.signInRestart();
              }}
            >
              {t('app.cancel')}
            </Button>
          </>
        ) : (
          <Button
            variant="primary"
            size="lg"
            wide
            type="submit"
            disabled={blocked || address.trim() === ''}
          >
            {t('app.signin.continue')}
          </Button>
        )}
      </form>
      <WithoutServer />
    </>
  );
}

import type { SignInState } from '../../backend/types';
import { Icon, Logo, Spinner } from '../../design';
import { useT } from '../../i18n/react';
import { DomainChip } from './DomainChip';

interface StepProps {
  readonly signIn: SignInState;
}

export function ProvisioningStep({ signIn }: StepProps) {
  const t = useT();
  const done = signIn.provisioningDone;
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.setup.title')}</h1>
      </div>
      <ol className="stack stack-small provision-list" aria-live="polite">
        <li className="row">
          <span className="provision-ok">
            <Icon name="check" />
          </span>
          <span>
            {signIn.displayName === null
              ? t('app.signin.setup.signed_in_anon')
              : t('app.signin.setup.signed_in', { name: signIn.displayName })}
          </span>
        </li>
        {done >= 2 ? (
          <li className="row">
            <span className="provision-ok">
              <Icon name="check" />
            </span>
            <span>{t('app.signin.setup.accounts', { count: signIn.acceptedAccounts })}</span>
          </li>
        ) : null}
        <li className="row">
          <Spinner />
          <span>{t('app.signin.setup.registering')}</span>
        </li>
      </ol>
    </>
  );
}

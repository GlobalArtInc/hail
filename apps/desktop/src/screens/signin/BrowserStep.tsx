import { useActions } from '../../backend/react';
import type { SignInState } from '../../backend/types';
import { Button, Logo, Spinner } from '../../design';
import { useT } from '../../i18n/react';
import { DomainChip } from './DomainChip';

interface StepProps {
  readonly signIn: SignInState;
}

export function BrowserStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const domain = signIn.domain ?? '';
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.browser.title')}</h1>
        <p>{t('app.signin.browser.body', { domain })}</p>
      </div>
      <div className="row center" role="status" aria-label={t('app.signin.browser.title')}>
        <Spinner large />
      </div>
      <Button
        variant="ghost"
        wide
        onClick={() => {
          actions.signInBack();
        }}
      >
        {t('app.cancel')}
      </Button>
      <p className="hint hint-center">{t('app.signin.browser.check', { domain })}</p>
    </>
  );
}

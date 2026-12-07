import { useActions } from '../../backend/react';
import type { SignInMethodKind, SignInState } from '../../backend/types';
import { Banner, Button, Icon, Logo } from '../../design';
import type { IconName } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import { useNavigate } from '../../router/route';
import { DifferentServer } from './Actions';
import { DomainChip } from './DomainChip';
import { FailureBanner } from './FailureBanner';
import { useBlocked } from './useBlocked';

const METHOD_ICON: Readonly<Record<SignInMethodKind, IconName>> = {
  challenge: 'key',
  browser: 'globe',
  unsupported: 'laptop',
};

const METHOD_HINT: Readonly<Record<SignInMethodKind, TranslationKey>> = {
  challenge: 'app.signin.method.challenge',
  browser: 'app.signin.method.browser',
  unsupported: 'app.signin.method.unsupported',
};

interface StepProps {
  readonly signIn: SignInState;
}

export function MethodsStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const { lock, blocked } = useBlocked(signIn);
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.methods.title', { org: signIn.organisation ?? '' })}</h1>
        <p>{t('app.signin.methods.subtitle')}</p>
      </div>
      {signIn.failure === null ? null : (
        <FailureBanner signIn={signIn} failure={signIn.failure} lock={lock} />
      )}
      <ul className="stack">
        {signIn.methods.map((method) => (
          <li key={method.id}>
            <button
              type="button"
              className="method-btn"
              disabled={blocked || method.kind === 'unsupported'}
              onClick={() => {
                actions.chooseSignInMethod(method.id);
              }}
            >
              <Icon name={METHOD_ICON[method.kind]} />
              <div>
                <strong>{method.label}</strong>
                <span>{t(METHOD_HINT[method.kind])}</span>
              </div>
              {method.kind === 'unsupported' ? null : (
                <Icon name={method.kind === 'browser' ? 'external' : 'chevron-right'} />
              )}
            </button>
          </li>
        ))}
      </ul>
      <DifferentServer />
    </>
  );
}

export function NewerStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const navigate = useNavigate();
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.methods.title', { org: signIn.organisation ?? '' })}</h1>
      </div>
      <Banner tone="warning" icon="triangle-alert" role="alert" title={t('app.signin.newer.title')}>
        {t('app.signin.newer.body')}
      </Banner>
      <Button
        variant="primary"
        size="lg"
        wide
        onClick={() => {
          navigate('settings-about');
        }}
      >
        {t('app.update.install')}
      </Button>
      <Button
        wide
        onClick={() => {
          actions.signInBack();
        }}
      >
        {t('app.signin.back_methods')}
      </Button>
    </>
  );
}

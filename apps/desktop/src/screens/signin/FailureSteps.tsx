import { useActions, useSnapshot } from '../../backend/react';
import type { SignInState } from '../../backend/types';
import { Banner, Button, Logo } from '../../design';
import { useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';
import { DifferentServer, WithoutServer } from './Actions';
import { DomainChip } from './DomainChip';

interface StepProps {
  readonly signIn: SignInState;
}

export function TlsStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const domain = signIn.domain ?? '';
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.title')}</h1>
      </div>
      <Banner
        tone="danger"
        icon="shield"
        role="alert"
        title={t('app.signin.tls.title', { domain })}
      >
        {t('app.signin.tls.body')}
      </Banner>
      <Button
        variant="primary"
        size="lg"
        wide
        onClick={() => {
          actions.submitAddress(signIn.address);
        }}
      >
        {t('app.retry')}
      </Button>
      <DifferentServer />
    </>
  );
}

export function OfflineStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const unavailable = signIn.failure === 'unavailable';
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.title')}</h1>
      </div>
      {unavailable ? (
        <Banner
          tone="warning"
          icon="server"
          role="alert"
          title={t('app.signin.unreachable.title', { domain: signIn.domain ?? '' })}
        >
          {t('app.signin.unreachable.body')}
        </Banner>
      ) : (
        <Banner tone="warning" icon="wifi-off" role="alert" title={t('app.offline.title')}>
          {t('app.signin.offline.body')}
        </Banner>
      )}
      <Button
        variant="primary"
        size="lg"
        wide
        disabled={signIn.busy}
        onClick={() => {
          actions.submitAddress(signIn.address);
        }}
      >
        {t('app.retry')}
      </Button>
      {unavailable ? <DifferentServer /> : null}
      <WithoutServer />
    </>
  );
}

export function UpdateStep({ signIn }: StepProps) {
  const t = useT();
  const navigate = useNavigate();
  const version = useSnapshot().update.currentVersion;
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain} />
        <h1>{t('app.signin.methods.title', { org: signIn.organisation ?? '' })}</h1>
      </div>
      <Banner
        tone="warning"
        icon="download"
        role="alert"
        title={t('app.update.required.server', { version: signIn.requiredVersion ?? '' })}
      >
        {t('app.update.required.have', { version })}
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
      <DifferentServer />
    </>
  );
}

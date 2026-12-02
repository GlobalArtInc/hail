import { useState } from 'react';
import type { SyntheticEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import type { SignInState } from '../../backend/types';
import { Banner, Button, Chip, DevBanner, Icon, Logo, Spinner, TextField } from '../../design';
import type { IconName } from '../../design';
import { useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';
import { ErrorBanner } from '../../shell/ErrorBanner';
import { ChallengeForm } from './ChallengeForm';

const METHOD_ICON: Readonly<Record<string, IconName>> = {
  challenge: 'key',
  browser: 'globe',
  unsupported: 'laptop',
};

interface StepProps {
  readonly signIn: SignInState;
}

function AddressStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const [address, setAddress] = useState(signIn.address);
  const resolving = signIn.step === 'resolving';
  const notFound = signIn.step === 'notfound';
  const domain = signIn.domain ?? '';
  const submit = (event: SyntheticEvent<HTMLFormElement>) => {
    event.preventDefault();
    actions.submitAddress(address);
  };
  return (
    <>
      <div className="signin-head">
        <Logo />
        <h1>{t('app.signin.title')}</h1>
        <p>{t('app.signin.subtitle')}</p>
      </div>
      <form onSubmit={submit}>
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
          <Button variant="primary" size="lg" wide type="submit" disabled={address.trim() === ''}>
            {t('app.signin.continue')}
          </Button>
        )}
      </form>
      <WithoutServer />
    </>
  );
}

function WithoutServer() {
  const t = useT();
  const actions = useActions();
  const navigate = useNavigate();
  return (
    <div className="stack stack-tight hint-center">
      <Button
        variant="ghost"
        wide
        onClick={() => {
          actions.continueWithoutServer();
          navigate('keypad');
        }}
      >
        {t('app.signin.no_server')}
      </Button>
      <p className="hint">{t('app.signin.no_server.hint')}</p>
    </div>
  );
}

function DifferentServer() {
  const t = useT();
  const actions = useActions();
  return (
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
  );
}

function TlsStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const domain = signIn.domain ?? '';
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={domain} />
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

function OfflineStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  return (
    <>
      <div className="signin-head">
        <Logo />
        <h1>{t('app.signin.title')}</h1>
      </div>
      <Banner tone="warning" icon="wifi-off" role="alert" title={t('app.offline.title')}>
        {t('app.signin.offline.body')}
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
      <WithoutServer />
    </>
  );
}

interface DomainChipProps {
  readonly domain: string;
}

function DomainChip({ domain }: DomainChipProps) {
  return (
    <span className="domain-chip">
      <Chip icon="lock">
        <span className="mono">{domain}</span>
      </Chip>
    </span>
  );
}

function UpdateStep({ signIn }: StepProps) {
  const t = useT();
  const navigate = useNavigate();
  const version = useSnapshot().update.currentVersion;
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain ?? ''} />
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

function MethodsStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain ?? ''} />
        <h1>{t('app.signin.methods.title', { org: signIn.organisation ?? '' })}</h1>
        <p>{t('app.signin.methods.subtitle')}</p>
      </div>
      <ul className="stack">
        {signIn.methods.map((method) => (
          <li key={method.id}>
            <button
              type="button"
              className="method-btn"
              disabled={method.kind === 'unsupported'}
              onClick={() => {
                actions.chooseSignInMethod(method.id);
              }}
            >
              <Icon name={METHOD_ICON[method.kind] ?? 'key'} />
              <div>
                <strong>{method.label}</strong>
                <span>
                  {method.kind === 'challenge'
                    ? t('app.signin.method.challenge')
                    : method.kind === 'browser'
                      ? t('app.signin.method.browser')
                      : t('app.signin.method.unsupported')}
                </span>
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

function NewerStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const navigate = useNavigate();
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain ?? ''} />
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

function BrowserStep({ signIn }: StepProps) {
  const t = useT();
  const actions = useActions();
  const domain = signIn.domain ?? '';
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={domain} />
        <h1>{t('app.signin.browser.title')}</h1>
        <p>{t('app.signin.browser.body', { domain })}</p>
      </div>
      <div className="row center" role="status">
        <Spinner large />
      </div>
      <Button wide icon="external">
        {t('app.signin.browser.reopen')}
      </Button>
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

function ProvisioningStep({ signIn }: StepProps) {
  const t = useT();
  const done = signIn.provisioningDone;
  return (
    <>
      <div className="signin-head">
        <Logo />
        <DomainChip domain={signIn.domain ?? ''} />
        <h1>{t('app.signin.setup.title')}</h1>
      </div>
      <ol className="stack stack-small provision-list" aria-live="polite">
        <li className="row">
          <span className="provision-ok">
            <Icon name="check" />
          </span>
          <span>{t('app.signin.setup.signed_in', { name: signIn.displayName ?? '' })}</span>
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

function StepBody({ signIn }: StepProps) {
  switch (signIn.step) {
    case 'address':
    case 'resolving':
    case 'notfound':
      return <AddressStep key="address" signIn={signIn} />;
    case 'tls':
      return <TlsStep signIn={signIn} />;
    case 'offline':
      return <OfflineStep signIn={signIn} />;
    case 'update':
      return <UpdateStep signIn={signIn} />;
    case 'methods':
      return <MethodsStep signIn={signIn} />;
    case 'newer':
      return <NewerStep signIn={signIn} />;
    case 'browser':
      return <BrowserStep signIn={signIn} />;
    case 'provisioning':
      return <ProvisioningStep signIn={signIn} />;
    case 'challenge':
    case 'challenge-error':
    case 'locked':
    case 'change':
    case 'otp':
      return <ChallengeForm key={signIn.step} signIn={signIn} />;
  }
}

export function SignInScreen() {
  const t = useT();
  const snapshot = useSnapshot();
  const { signIn } = snapshot;
  return (
    <div className="signin-shell">
      <div className="win-bar" data-tauri-drag-region>
        <span className="win-title titlebar-lead">{t('app.signin.window')}</span>
      </div>
      {snapshot.devMode ? <DevBanner /> : null}
      <ErrorBanner />
      <div className="signin">
        <StepBody signIn={signIn} />
        <p className="signin-foot">
          {t('app.signin.version', { version: snapshot.update.currentVersion })}
        </p>
      </div>
    </div>
  );
}

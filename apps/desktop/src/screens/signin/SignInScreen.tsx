import { useSnapshot } from '../../backend/react';
import type { SignInState } from '../../backend/types';
import { DevBanner } from '../../design';
import { useT } from '../../i18n/react';
import { ErrorBanner } from '../../shell/ErrorBanner';
import { SecretStoreBanner } from '../../shell/SecretStoreBanner';
import { AddressStep } from './AddressStep';
import { BrowserStep } from './BrowserStep';
import { ChallengeForm, challengeKey } from './ChallengeForm';
import { OfflineStep, TlsStep, UpdateStep } from './FailureSteps';
import { MethodsStep, NewerStep } from './MethodsStep';
import { ProvisioningStep } from './ProvisioningStep';

interface StepProps {
  readonly signIn: SignInState;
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
      return <ChallengeForm key={challengeKey(signIn)} signIn={signIn} />;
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
      <SecretStoreBanner />
      <div className="signin">
        <StepBody signIn={signIn} />
        <p className="signin-foot">
          {t('app.signin.version', { version: snapshot.update.currentVersion })}
        </p>
      </div>
    </div>
  );
}

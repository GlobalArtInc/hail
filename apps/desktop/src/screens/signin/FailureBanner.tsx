import type { SignInFailure, SignInState } from '../../backend/types';
import { Banner, Button } from '../../design';
import { useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';
import type { Lock } from './useLock';

interface FailureBannerProps {
  readonly signIn: SignInState;
  readonly failure: SignInFailure;
  readonly lock: Lock;
}

interface WaitBodyProps {
  readonly lock: Lock;
}

function WaitBody({ lock }: WaitBodyProps) {
  const t = useT();
  return (
    <span aria-live="off">
      {lock.locked
        ? t('app.signin.unavailable.wait', { seconds: lock.secondsLeft })
        : t('app.signin.unavailable.ready')}
    </span>
  );
}

export function FailureBanner({ signIn, failure, lock }: FailureBannerProps) {
  const t = useT();
  const navigate = useNavigate();
  const domain = signIn.domain ?? '';
  const waiting = signIn.retryAtMs !== null;
  switch (failure) {
    case 'offline':
      return (
        <Banner tone="warning" icon="wifi-off" role="alert" title={t('app.offline.title')}>
          {t('app.signin.offline.body')}
        </Banner>
      );
    case 'tls':
      return (
        <Banner
          tone="danger"
          icon="shield"
          role="alert"
          title={t('app.signin.tls.title', { domain })}
        >
          {t('app.signin.tls.body')}
        </Banner>
      );
    case 'unavailable':
      if (waiting) {
        return (
          <Banner
            tone="warning"
            icon="clock"
            role="alert"
            title={t('app.signin.unavailable.title', { domain })}
          >
            <WaitBody lock={lock} />
          </Banner>
        );
      }
      return (
        <Banner
          tone="warning"
          icon="triangle-alert"
          role="alert"
          title={t('app.signin.failure.unavailable.title')}
        >
          {t('app.signin.failure.unavailable.body')}
        </Banner>
      );
    case 'rejected':
      return (
        <Banner
          tone="danger"
          icon="circle-alert"
          role="alert"
          title={t('app.signin.failure.rejected.title')}
        >
          {t('app.signin.failure.rejected.body')}
        </Banner>
      );
    case 'timed-out':
      return (
        <Banner
          tone="warning"
          icon="clock"
          role="alert"
          title={t('app.signin.failure.timed_out.title')}
        >
          {t('app.signin.failure.timed_out.body')}
        </Banner>
      );
    case 'needs-update':
      return (
        <Banner
          tone="warning"
          icon="triangle-alert"
          role="alert"
          title={t('app.signin.newer.title')}
          actions={
            <Button
              size="sm"
              onClick={() => {
                navigate('settings-about');
              }}
            >
              {t('app.update.install')}
            </Button>
          }
        >
          {t('app.signin.newer.body')}
        </Banner>
      );
    case 'not-found':
      return (
        <Banner
          tone="danger"
          icon="circle-alert"
          role="alert"
          title={t('app.signin.notfound', { domain })}
        />
      );
  }
}

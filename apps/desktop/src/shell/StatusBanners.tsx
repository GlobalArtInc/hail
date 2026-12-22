import { useActions, useSnapshot } from '../backend/react';
import { Banner, Button, LiveRegion } from '../design';
import { CallFailureBanner } from './CallFailureBanner';
import { ErrorBanner } from './ErrorBanner';
import { SecretStoreBanner } from './SecretStoreBanner';
import { useT } from '../i18n/react';
import { hrefFor, useNavigate } from '../router/route';
import { RegistrationFailureText } from './RegistrationFailureText';

export function StatusBanners() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const navigate = useNavigate();
  const needsUpdate = snapshot.accounts.find((account) => account.status === 'needs-update');
  const failed = snapshot.accounts.find((account) => account.status === 'failed');

  return (
    <>
      <ErrorBanner />
      <CallFailureBanner />
      <SecretStoreBanner />
      <LiveRegion>
        {snapshot.network === 'offline' ? (
          <div className="pane-banner">
            <Banner tone="warning" icon="wifi-off" title={t('app.offline.title')}>
              {t('app.offline.body')}
            </Banner>
          </div>
        ) : snapshot.server === 'unreachable' ? (
          <div className="pane-banner">
            <Banner tone="info" icon="info" title={t('app.unreachable.title')}>
              {t('app.unreachable.body')}
            </Banner>
          </div>
        ) : null}
        {needsUpdate === undefined ? null : (
          <div className="pane-banner">
            <Banner
              tone="warning"
              icon="triangle-alert"
              title={t('app.account_update.title')}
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
              {t('app.account_update.body')}
            </Banner>
          </div>
        )}
        {failed === undefined ? null : (
          <div className="pane-banner">
            <Banner
              tone="danger"
              icon="circle-alert"
              title={t('app.reg_failed.title', { account: failed.label })}
              actions={
                <>
                  <a className="btn btn-sm" href={hrefFor('diagnostics')}>
                    {t('app.reg_failed.details')}
                  </a>
                  <Button
                    size="sm"
                    onClick={() => {
                      actions.retryRegistration();
                    }}
                  >
                    {t('app.retry')}
                  </Button>
                </>
              }
            >
              <RegistrationFailureText failure={failed.registrationFailure} />
            </Banner>
          </div>
        )}
      </LiveRegion>
    </>
  );
}

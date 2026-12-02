import { useActions, useSnapshot } from '../backend/react';
import { Banner, Button } from '../design';
import { useT } from '../i18n/react';
import { hrefFor, useNavigate } from '../router/route';

export function StatusBanners() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const navigate = useNavigate();
  const needsUpdate = snapshot.accounts.find((account) => account.status === 'needs-update');
  const failed = snapshot.accounts.find((account) => account.status === 'failed');
  const error = snapshot.error;
  const errorTitle =
    error?.code === 'core-failed' ? t('error.core_failed.title') : t('error.not_available.title');
  const errorBody =
    error?.code === 'core-failed' ? t('error.core_failed.body') : t('error.not_available.body');

  return (
    <>
      {error === null ? null : (
        <div className="pane-banner">
          <Banner
            tone="danger"
            icon="circle-alert"
            role="alert"
            title={errorTitle}
            actions={
              <Button
                size="sm"
                onClick={() => {
                  actions.dismissError();
                }}
              >
                {t('error.dismiss')}
              </Button>
            }
          >
            {errorBody}
          </Banner>
        </div>
      )}
      {snapshot.network === 'offline' ? (
        <div className="pane-banner">
          <Banner tone="warning" icon="wifi-off" role="status" title={t('app.offline.title')}>
            {t('app.offline.body')}
          </Banner>
        </div>
      ) : snapshot.server === 'unreachable' ? (
        <div className="pane-banner">
          <Banner tone="info" icon="info" role="status" title={t('app.unreachable.title')}>
            {t('app.unreachable.body')}
          </Banner>
        </div>
      ) : null}
      {needsUpdate === undefined ? null : (
        <div className="pane-banner">
          <Banner
            tone="warning"
            icon="triangle-alert"
            role="status"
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
            role="status"
            title={t('app.reg_failed.title')}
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
            {t('app.reg_failed.body')}
          </Banner>
        </div>
      )}
    </>
  );
}

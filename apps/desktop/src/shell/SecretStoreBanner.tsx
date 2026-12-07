import { useSnapshot } from '../backend/react';
import { Banner } from '../design';
import { useT } from '../i18n/react';

export function SecretStoreBanner() {
  const t = useT();
  const store = useSnapshot().secretStore;
  if (store === null || store.kind === 'system') {
    return null;
  }
  if (store.kind === 'login-keychain') {
    return (
      <div className="pane-banner">
        <Banner tone="info" icon="info" title={t('app.secret_store.login_keychain.title')}>
          {t('app.secret_store.login_keychain.body')}
        </Banner>
      </div>
    );
  }
  return (
    <div className="pane-banner">
      <Banner tone="warning" icon="triangle-alert" title={t('app.secret_store.ephemeral.title')}>
        {t('app.secret_store.ephemeral.body')}
        {store.reason === null ? null : (
          <>
            {' '}
            <span className="mono">{t('app.secret_store.reason', { reason: store.reason })}</span>
          </>
        )}
      </Banner>
    </div>
  );
}

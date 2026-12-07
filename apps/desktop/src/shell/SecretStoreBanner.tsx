import { useSnapshot } from '../backend/react';
import { Banner } from '../design';
import { useT } from '../i18n/react';
import type { TranslationKey } from '../i18n';

const REASON_KEYS: Readonly<Record<string, TranslationKey>> = {
  missing_entitlement: 'app.secret_store.reason.missing_entitlement',
  no_keychain: 'app.secret_store.reason.no_keychain',
  no_session_bus: 'app.secret_store.reason.no_session_bus',
  no_secret_service: 'app.secret_store.reason.no_secret_service',
  no_default_collection: 'app.secret_store.reason.no_default_collection',
  unsupported_platform: 'app.secret_store.reason.unsupported_platform',
};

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
            <span title={store.reason}>
              {t(REASON_KEYS[store.reason] ?? 'app.secret_store.reason.unknown')}
            </span>
          </>
        )}
      </Banner>
    </div>
  );
}

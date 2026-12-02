import { Navigate, Outlet, useLocation } from 'react-router';
import { LinkButton } from '../components/Button';
import { ErrorState } from '../components/Display';
import { t } from '../i18n';
import { AppShell } from './AppShell';
import { useSessionContext } from './SessionProvider';

export function LoadingScreen() {
  return (
    <div className="auth-main" aria-busy="true">
      <div className="spinner spinner-lg" aria-hidden="true" />
      <p className="visually-hidden" role="status">
        {t('console.common.loading')}
      </p>
    </div>
  );
}

export function RequireSession() {
  const { state, refresh } = useSessionContext();
  const location = useLocation();
  if (state.status === 'loading') {
    return <LoadingScreen />;
  }
  if (state.status === 'anonymous') {
    return (
      <Navigate
        to="/login"
        replace
        state={{ from: location.pathname + location.search, expired: state.reason === 'expired' }}
      />
    );
  }
  if (state.status === 'error') {
    return (
      <div className="auth-main">
        <ErrorState
          title={t('console.session.error.title')}
          error={state.error}
          onRetry={refresh}
        />
      </div>
    );
  }
  return <AppShell />;
}

export function RedirectIfSignedIn() {
  const { state } = useSessionContext();
  if (state.status === 'authenticated') {
    return <Navigate to="/" replace />;
  }
  return <Outlet />;
}

export function NotFoundPage() {
  return (
    <div className="card">
      <div className="empty">
        <h1 className="section-title">{t('console.notfound.title')}</h1>
        <p>{t('console.notfound.body')}</p>
        <div className="actions">
          <LinkButton to="/">{t('console.notfound.back')}</LinkButton>
        </div>
      </div>
    </div>
  );
}

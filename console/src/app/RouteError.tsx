import { useRouteError } from 'react-router';
import { Button } from '../components/Button';
import { errorSummary } from '../components/Display';
import { Icon } from '../components/Icon';
import { t } from '../i18n';

export interface RouteErrorProps {
  standalone?: boolean;
}

function reload(): void {
  window.location.reload();
}

export function RouteError({ standalone = false }: RouteErrorProps) {
  const summary = errorSummary(useRouteError());
  const card = (
    <div className="card" role="alert">
      <div className="empty empty-error">
        <div className="empty-icon">
          <Icon name="circle-alert" />
        </div>
        <h2>{t('console.crash.title')}</h2>
        <p>{t('console.crash.body')}</p>
        <p className="problem">
          {t('console.common.error.code', { code: summary.code, request: summary.request })}
        </p>
        <div className="actions">
          <Button variant="primary" icon="refresh" onClick={reload}>
            {t('console.crash.reload')}
          </Button>
        </div>
      </div>
    </div>
  );
  return standalone ? <main className="auth-main">{card}</main> : card;
}

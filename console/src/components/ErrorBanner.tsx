import { isApiError } from '../api/errors';
import { t } from '../i18n';
import { Banner } from './Display';
import { errorSummary } from './Display';

export interface ErrorBannerProps {
  error: unknown;
  title: string;
  className?: string;
}

export function ErrorBanner({ error, title, className }: ErrorBannerProps) {
  const summary = errorSummary(error);
  const code = isApiError(error) ? error.code : '';
  const conflict = code === 'precondition_failed' || code === 'conflict';
  const forbidden = code === 'forbidden' || code === 'csrf_invalid';
  const message =
    code === 'cannot_disable_self'
      ? t('console.common.cannot_disable_self')
      : code === 'cannot_revoke_self'
        ? t('console.common.cannot_revoke_self')
        : code === 'last_admin'
          ? t('console.common.last_admin')
          : code === 'console_sign_in_method'
            ? t('console.common.console_sign_in_method')
            : conflict
              ? t('console.common.conflict')
              : forbidden
                ? t('console.common.forbidden')
                : t('console.common.error.body');
  return (
    <Banner tone="danger" role="alert" title={title} className={className}>
      <span>{message}</span>
      <span className="problem">
        {t('console.common.error.code', { code: summary.code, request: summary.request })}
      </span>
    </Banner>
  );
}

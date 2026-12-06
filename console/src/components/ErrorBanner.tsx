import { errorMessageKey, isStale } from '../api/errorText';
import { t } from '../i18n';
import { Button } from './Button';
import { Banner, errorSummary } from './Display';

export interface ErrorBannerProps {
  error: unknown;
  title: string;
  className?: string;
  onReload?: (() => void) | undefined;
}

export function ErrorBanner({ error, title, className, onReload }: ErrorBannerProps) {
  const summary = errorSummary(error);
  return (
    <Banner
      tone="danger"
      role="alert"
      title={title}
      className={className}
      actions={
        onReload !== undefined && isStale(error) ? (
          <Button size="sm" icon="refresh" onClick={onReload}>
            {t('console.common.reload')}
          </Button>
        ) : undefined
      }
    >
      <span>{t(errorMessageKey(error))}</span>
      <span className="problem">
        {t('console.common.error.code', { code: summary.code, request: summary.request })}
      </span>
    </Banner>
  );
}

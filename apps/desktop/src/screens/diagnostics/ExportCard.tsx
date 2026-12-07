import { useActions, useSnapshot } from '../../backend/react';
import { Banner, Button, LiveRegion } from '../../design';
import { useLocale, useT } from '../../i18n/react';
import { baseName, formatBytes } from './format';

export function ExportCard() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const { exportStatus, lastExport } = snapshot.diagnostics;
  const running = exportStatus === 'running';
  const coreReady = snapshot.core.status === 'running';

  return (
    <section className="card card-pad stack stack-small" aria-labelledby="diag-export-title">
      <div className="row">
        <div className="grow">
          <h2 className="section-title" id="diag-export-title">
            {t('app.diag.export.title')}
          </h2>
          <p className="hint">{t('app.diag.export.hint')}</p>
        </div>
        <Button
          size="sm"
          variant="primary"
          icon="download"
          busy={running}
          disabled={!coreReady}
          onClick={() => {
            if (!running) {
              actions.exportDiagnostics();
            }
          }}
        >
          {running ? t('app.diag.export.running') : t('app.diag.export')}
        </Button>
      </div>
      {coreReady ? null : <p className="hint">{t('app.diag.export.core_not_ready')}</p>}
      <LiveRegion>
        {exportStatus === 'saved' && lastExport !== null ? (
          <Banner tone="success" icon="check">
            {t('app.diag.export.saved', {
              file: baseName(lastExport.fileName),
              size: formatBytes(lastExport.bytes, locale),
            })}
          </Banner>
        ) : null}
        {exportStatus === 'saved' && lastExport?.logsTruncated === true ? (
          <Banner tone="warning" icon="triangle-alert">
            {t('app.diag.export.truncated')}
          </Banner>
        ) : null}
        {exportStatus === 'already-exists' ? (
          <Banner tone="warning" icon="triangle-alert" title={t('app.diag.export.exists.title')}>
            {t('app.diag.export.exists.body')}
          </Banner>
        ) : null}
      </LiveRegion>
      {exportStatus === 'failed' ? (
        <Banner
          tone="danger"
          icon="circle-alert"
          role="alert"
          title={t('app.diag.export.failed.title')}
        >
          {t('app.diag.export.failed.body')}
        </Banner>
      ) : null}
    </section>
  );
}

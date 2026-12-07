import { useActions, useSnapshot } from '../../backend/react';
import type { CallStats, QualityLevel } from '../../backend/types';
import {
  Banner,
  Button,
  DevBanner,
  EmptyState,
  IconButton,
  LiveRegion,
  Switch,
} from '../../design';
import { formatDuration } from '../../i18n';
import type { Locale, Translate, TranslationKey } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';
import { ErrorBanner } from '../../shell/ErrorBanner';

interface SparkProps {
  readonly label: string;
  readonly loss: readonly number[];
  readonly jitter: readonly number[];
}

interface CallMetricsProps {
  readonly stats: CallStats;
  readonly t: Translate;
  readonly locale: Locale;
}

interface MetricProps {
  readonly label: string;
  readonly value: string;
  readonly detail?: string | undefined;
  readonly warn?: boolean | undefined;
}

const QUALITY_KEYS: Readonly<Record<QualityLevel, TranslationKey>> = {
  good: 'app.quality.good',
  fair: 'app.quality.fair',
  poor: 'app.quality.poor',
};

const CHART_WIDTH = 600;
const CHART_HEIGHT = 72;
const LOSS_CEILING = 10;
const JITTER_CEILING = 80;

function points(values: readonly number[], ceiling: number): string {
  if (values.length < 2) {
    return '';
  }
  const step = CHART_WIDTH / (values.length - 1);
  return values
    .map((value, index) => {
      const ratio = Math.min(1, Math.max(0, value / ceiling));
      return `${(index * step).toFixed(1)},${(CHART_HEIGHT - 4 - ratio * (CHART_HEIGHT - 8)).toFixed(1)}`;
    })
    .join(' ');
}

function Spark({ label, loss, jitter }: SparkProps) {
  return (
    <svg
      className="spark"
      viewBox={`0 0 ${String(CHART_WIDTH)} ${String(CHART_HEIGHT)}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={label}
    >
      <polyline className="spark-accent" points={points(loss, LOSS_CEILING)} />
      <polyline className="spark-warning" points={points(jitter, JITTER_CEILING)} />
    </svg>
  );
}

function Metric({ label, value, detail, warn }: MetricProps) {
  return (
    <div className={`metric${warn === true ? ' warn' : ''}`}>
      <span>{label}</span>
      <strong>{value}</strong>
      {detail === undefined ? null : <small>{detail}</small>}
    </div>
  );
}

function unit(
  locale: Locale,
  value: number,
  name: 'millisecond' | 'percent',
  digits: number,
): string {
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit: name,
    unitDisplay: 'short',
    maximumFractionDigits: digits,
    minimumFractionDigits: digits,
  }).format(value);
}

function CallMetrics({ stats, t, locale }: CallMetricsProps) {
  const level = t(QUALITY_KEYS[stats.quality]);
  const lossWarn = stats.lossPercent > 3;
  const jitterWarn = stats.jitterMs > 30;
  const mosWarn = stats.mos < 3.3;
  return (
    <div className="metrics">
      <Metric
        label={t('app.diag.codec')}
        value={stats.codec}
        detail={t('app.diag.codec.detail', { rate: stats.rateKbps })}
      />
      <Metric
        label={t('app.diag.loss')}
        value={unit(locale, stats.lossPercent, 'percent', 1)}
        detail={t('app.diag.last10')}
        warn={lossWarn}
      />
      <Metric
        label={t('app.diag.jitter')}
        value={unit(locale, stats.jitterMs, 'millisecond', 0)}
        detail={t('app.diag.last10')}
        warn={jitterWarn}
      />
      <Metric label={t('app.diag.rtt')} value={unit(locale, stats.rttMs, 'millisecond', 0)} />
      <Metric
        label={t('app.diag.mos')}
        value={stats.mos.toFixed(1)}
        detail={t('app.diag.mos.scale', { level })}
        warn={mosWarn}
      />
      <Metric
        label={t('app.diag.path')}
        value={stats.path === 'direct' ? t('app.diag.path.direct') : stats.path}
        detail={t('app.diag.path.detail')}
      />
    </div>
  );
}

export function DiagnosticsScreen() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const navigate = useNavigate();
  const { diagnostics } = snapshot;
  const stats = diagnostics.call;
  const poor = stats !== null && (stats.quality === 'poor' || stats.lossPercent > 3);

  const exportButton = (primary: boolean) => (
    <Button
      size="sm"
      variant={primary ? 'primary' : 'default'}
      icon="download"
      onClick={() => {
        actions.exportDiagnostics();
      }}
    >
      {t('app.diag.export')}
    </Button>
  );

  return (
    <div className="settings-shell">
      <div className="win-bar" data-tauri-drag-region>
        <span className="titlebar-lead">
          <IconButton
            icon="arrow-left"
            label={t('app.back')}
            onClick={() => {
              navigate('keypad');
            }}
          />
        </span>
        <span className="win-title">{t('app.diag.title')}</span>
      </div>
      {snapshot.devMode ? <DevBanner /> : null}
      <ErrorBanner />
      <div className="diag">
        <LiveRegion>
          {diagnostics.lastExport === null ? null : (
            <Banner tone="success" icon="check">
              {t('app.diag.exported', { file: diagnostics.lastExport.fileName })}
            </Banner>
          )}
        </LiveRegion>
        {stats === null ? (
          <>
            <div className="card">
              <div className="diag-empty">
                <EmptyState
                  icon="activity"
                  title={t('app.diag.idle.title')}
                  body={t('app.diag.idle.body')}
                  actions={exportButton(false)}
                />
              </div>
            </div>
            <section className="card card-pad stack stack-small">
              <h3 className="section-title">{t('app.diag.registrations')}</h3>
              <dl className="dl">
                {diagnostics.registrations.map((registration) => (
                  <RegistrationRow
                    key={registration.accountId}
                    label={registration.label}
                    minutes={registration.renewsInMinutes}
                    registered={registration.registered}
                  />
                ))}
              </dl>
            </section>
            <section className="card card-pad stack stack-small">
              <h3 className="section-title">{t('app.diag.network')}</h3>
              <dl className="dl">
                <dt>{t('app.diag.local')}</dt>
                <dd className="mono">{diagnostics.localAddress}</dd>
                <dt>{t('app.diag.public')}</dt>
                <dd className="mono">{diagnostics.publicAddress}</dd>
              </dl>
            </section>
          </>
        ) : (
          <>
            <div className="row">
              <div className="grow">
                <h2 className="section-title">
                  {t('app.diag.call_with', { name: stats.partyName })}
                </h2>
                <p className="hint">
                  {formatDuration(stats.elapsedSeconds, locale)} {'·'} {stats.accountLabel}
                </p>
              </div>
              <Button size="sm" icon="copy">
                {t('app.diag.copy')}
              </Button>
              {exportButton(true)}
            </div>
            {poor ? (
              <Banner
                tone="warning"
                icon="triangle-alert"
                role="status"
                title={t('app.diag.poor.title')}
              >
                {t('app.diag.poor.body')}
              </Banner>
            ) : null}
            <CallMetrics stats={stats} t={t} locale={locale} />
            <div className="card card-pad stack stack-small">
              <div className="row">
                <strong>{t('app.diag.chart')}</strong>
                <span className="spacer" />
                <span className="row spark-legend">
                  <i className="legend-swatch legend-accent" />
                  <span>{t('app.diag.loss')}</span>
                </span>
                <span className="row spark-legend">
                  <i className="legend-swatch legend-warning" />
                  <span>{t('app.diag.jitter')}</span>
                </span>
              </div>
              <Spark
                label={t('app.diag.chart.label')}
                loss={diagnostics.lossSeries}
                jitter={diagnostics.jitterSeries}
              />
            </div>
            <section className="card card-pad stack stack-small">
              <h3 className="section-title">{t('app.diag.connection')}</h3>
              <dl className="dl">
                <dt>{t('app.diag.signalling')}</dt>
                <dd>{t('app.diag.signalling.value', { host: stats.signallingHost })}</dd>
                <dt>{t('app.diag.media')}</dt>
                <dd>{t('app.diag.media.value')}</dd>
                <dt>{t('app.diag.local')}</dt>
                <dd className="mono">{stats.localAddress}</dd>
                <dt>{t('app.diag.public')}</dt>
                <dd className="mono">{stats.publicAddress}</dd>
                <dt>{t('app.diag.remote')}</dt>
                <dd className="mono">{stats.remoteAddress}</dd>
              </dl>
            </section>
          </>
        )}
        <section className="card card-pad stack stack-small">
          <div className="switch-row">
            <div>
              <label className="label" htmlFor="diag-trace">
                {t('app.diag.trace')}
              </label>
              <p className="hint">{t('app.diag.trace.hint')}</p>
            </div>
            <Switch
              label={t('app.diag.trace')}
              checked={diagnostics.traceEnabled}
              onChange={actions.setTrace}
            />
          </div>
        </section>
      </div>
    </div>
  );
}

interface RegistrationRowProps {
  readonly label: string;
  readonly minutes: number;
  readonly registered: boolean;
}

function RegistrationRow({ label, minutes, registered }: RegistrationRowProps) {
  const t = useT();
  return (
    <>
      <dt>{label}</dt>
      <dd>
        {registered
          ? t('app.diag.reg.ok', { transport: t('app.transport.tls'), minutes })
          : t('app.account.failed')}
      </dd>
    </>
  );
}

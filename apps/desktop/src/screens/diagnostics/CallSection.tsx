import type {
  Call,
  MediaEncryption,
  MediaPath,
  ReportedCallStats,
  SignallingSecurity,
} from '../../backend/types';
import { Banner } from '../../design';
import { formatDuration } from '../../i18n';
import type { Locale, Translate, TranslationKey } from '../../i18n';
import { formatDecimal, formatUnit } from './format';

interface CallSectionProps {
  readonly call: Call;
  readonly accountLabel: string;
  readonly stats: ReportedCallStats | null;
  readonly lossSeries: readonly number[];
  readonly jitterSeries: readonly number[];
  readonly t: Translate;
  readonly locale: Locale;
}

interface MetricProps {
  readonly label: string;
  readonly value: string | null;
  readonly detail?: string | undefined;
  readonly warn?: boolean | undefined;
  readonly t: Translate;
}

interface RowProps {
  readonly label: string;
  readonly value: string | null;
  readonly mono?: boolean | undefined;
  readonly t: Translate;
}

interface SparkProps {
  readonly label: string;
  readonly loss: readonly number[];
  readonly jitter: readonly number[];
}

const PATH_KEYS: Readonly<Record<MediaPath, TranslationKey>> = {
  direct: 'app.diag.path.direct',
  relay: 'app.diag.path.relay',
};

const SIGNALLING_KEYS: Readonly<Record<SignallingSecurity, TranslationKey>> = {
  tls: 'app.diag.signalling.tls',
  unencrypted: 'app.diag.signalling.unencrypted',
};

const ENCRYPTION_KEYS: Readonly<Record<MediaEncryption, TranslationKey>> = {
  none: 'app.diag.encryption.none',
  'sdes-srtp': 'app.diag.encryption.sdes',
  'dtls-srtp': 'app.diag.encryption.dtls',
};

const CHART_WIDTH = 600;
const CHART_HEIGHT = 72;
const LOSS_CEILING = 10;
const JITTER_CEILING = 80;
const LOSS_WARN_PERCENT = 3;
const JITTER_WARN_MS = 30;
const MOS_WARN = 3.3;

function points(values: readonly number[], ceiling: number): string {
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

function Metric({ label, value, detail, warn, t }: MetricProps) {
  return (
    <div className={`metric${warn === true ? ' warn' : ''}`}>
      <span>{label}</span>
      {value === null ? (
        <strong className="metric-missing">{t('app.diag.not_reported')}</strong>
      ) : (
        <strong>{value}</strong>
      )}
      {detail === undefined || value === null ? null : <small>{detail}</small>}
    </div>
  );
}

function Row({ label, value, mono, t }: RowProps) {
  return (
    <>
      <dt>{label}</dt>
      <dd className={value === null ? 'muted' : mono === true ? 'mono' : undefined}>
        {value ?? t('app.diag.not_reported')}
      </dd>
    </>
  );
}

function lookup<K extends string>(
  keys: Readonly<Record<K, TranslationKey>>,
  value: K | null,
  t: Translate,
): string | null {
  return value === null ? null : t(keys[value]);
}

function exceeds(value: number | null, limit: number): boolean {
  return value !== null && value > limit;
}

function count(value: number | null, locale: Locale): string | null {
  return value === null ? null : new Intl.NumberFormat(locale).format(value);
}

function measured(
  value: number | null,
  locale: Locale,
  unit: 'millisecond' | 'percent',
  digits: number,
): string | null {
  return value === null ? null : formatUnit(locale, value, unit, digits);
}

export function CallSection({
  call,
  accountLabel,
  stats,
  lossSeries,
  jitterSeries,
  t,
  locale,
}: CallSectionProps) {
  const lossWarn = exceeds(stats?.lossPercent ?? null, LOSS_WARN_PERCENT);
  const jitterWarn = exceeds(stats?.jitterMs ?? null, JITTER_WARN_MS);
  const mos = stats?.mos ?? null;
  const mosWarn = mos !== null && mos < MOS_WARN;
  const chart = lossSeries.length >= 2 && jitterSeries.length >= 2;
  return (
    <>
      <div className="row">
        <div className="grow">
          <h2 className="section-title">
            {t('app.diag.call_with', { name: call.party.name ?? call.party.number })}
          </h2>
          <p className="hint">
            {formatDuration(call.elapsedSeconds, locale)} {'·'} {accountLabel}
          </p>
        </div>
      </div>
      {stats === null ? (
        <Banner tone="info" icon="info" title={t('app.diag.silent.title')}>
          {t('app.diag.silent.body')}
        </Banner>
      ) : null}
      {lossWarn ? (
        <Banner tone="warning" icon="triangle-alert" role="status" title={t('app.diag.poor.title')}>
          {t('app.diag.poor.body')}
        </Banner>
      ) : null}
      <div className="metrics">
        <Metric label={t('app.diag.codec')} value={stats?.codec ?? null} t={t} />
        <Metric
          label={t('app.diag.loss')}
          value={measured(stats?.lossPercent ?? null, locale, 'percent', 1)}
          warn={lossWarn}
          t={t}
        />
        <Metric
          label={t('app.diag.jitter')}
          value={measured(stats?.jitterMs ?? null, locale, 'millisecond', 0)}
          warn={jitterWarn}
          t={t}
        />
        <Metric
          label={t('app.diag.rtt')}
          value={measured(stats?.rttMs ?? null, locale, 'millisecond', 0)}
          t={t}
        />
        <Metric
          label={t('app.diag.mos')}
          value={mos === null ? null : formatDecimal(locale, mos, 1)}
          detail={t('app.diag.mos.range')}
          warn={mosWarn}
          t={t}
        />
        <Metric
          label={t('app.diag.path')}
          value={lookup(PATH_KEYS, stats?.path ?? null, t)}
          t={t}
        />
      </div>
      {chart ? (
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
          <Spark label={t('app.diag.chart.label')} loss={lossSeries} jitter={jitterSeries} />
        </div>
      ) : null}
      <section className="card card-pad stack stack-small">
        <h3 className="section-title">{t('app.diag.connection')}</h3>
        <dl className="dl">
          <Row
            label={t('app.diag.signalling')}
            value={lookup(SIGNALLING_KEYS, stats?.signalling ?? null, t)}
            t={t}
          />
          <Row
            label={t('app.diag.encryption')}
            value={lookup(ENCRYPTION_KEYS, stats?.mediaEncryption ?? null, t)}
            t={t}
          />
          <Row label={t('app.diag.local')} value={stats?.localAddress ?? null} mono t={t} />
          <Row label={t('app.diag.remote')} value={stats?.remoteAddress ?? null} mono t={t} />
          <Row
            label={t('app.diag.packets.sent')}
            value={count(stats?.packetsSent ?? null, locale)}
            t={t}
          />
          <Row
            label={t('app.diag.packets.received')}
            value={count(stats?.packetsReceived ?? null, locale)}
            t={t}
          />
          <Row
            label={t('app.diag.packets.lost')}
            value={count(stats?.packetsLost ?? null, locale)}
            t={t}
          />
        </dl>
      </section>
    </>
  );
}

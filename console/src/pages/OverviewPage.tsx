import { Link } from 'react-router';
import type { AttentionItem, Overview } from '../api/contract';
import { errorCode } from '../api/errorText';
import { useApi } from '../app/ApiProvider';
import { auditActionLabel, auditActorLabel } from '../audit';
import { LinkButton } from '../components/Button';
import { Badge, EmptyState, ErrorState, PageHead, Skeleton } from '../components/Display';
import { Icon } from '../components/Icon';
import type { IconName } from '../components/Icon';
import { Card } from '../components/Panels';
import { formatList, formatTime } from '../format';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';

const ATTENTION_ICONS: Record<AttentionItem['kind'], IconName> = {
  unassigned_accounts: 'alert',
  unencrypted_server: 'alert',
  locked_user: 'lock',
  pending_user: 'key',
};

interface AttentionText {
  title: string;
  body: string;
  to: string;
}

function textParam(item: AttentionItem, name: string): string {
  return String(item.params[name] ?? '');
}

function attentionText(item: AttentionItem): AttentionText {
  const id = item.link.id ?? '';
  switch (item.kind) {
    case 'unassigned_accounts':
      return {
        title: t('console.overview.att.unassigned', { count: Number(item.params.count ?? 0) }),
        body: t('console.overview.att.unassigned.body', { names: textParam(item, 'names') }),
        to: '/accounts',
      };
    case 'unencrypted_server':
      return {
        title: t('console.overview.att.unencrypted', {
          server: textParam(item, 'server'),
          transport: textParam(item, 'transport'),
        }),
        body: t('console.overview.att.unencrypted.body'),
        to: `/sip-servers/${id}`,
      };
    case 'locked_user':
      return {
        title: t('console.overview.att.locked', { name: textParam(item, 'name') }),
        body: t('console.overview.att.locked.body', {
          count: Number(item.params.count ?? 0),
          at: formatTime(textParam(item, 'at')),
          until: formatTime(textParam(item, 'until')),
        }),
        to: `/users/${id}`,
      };
    case 'pending_user':
      return {
        title: t('console.overview.att.pending', { name: textParam(item, 'name') }),
        body: t('console.overview.att.pending.body'),
        to: `/users/${id}`,
      };
  }
}

interface SetupStep {
  id: string;
  done: boolean;
  title: string;
  body: string;
  to: string | null;
}

function setupSteps(overview: Overview): SetupStep[] {
  const setup = overview.setup;
  return [
    {
      id: 'admin',
      done: setup.admin_created,
      title: t('console.overview.setup.admin'),
      body: t('console.overview.setup.admin.body'),
      to: null,
    },
    {
      id: 'server',
      done: setup.sip_server,
      title: t('console.overview.setup.server'),
      body: t('console.overview.setup.server.body'),
      to: '/sip-servers/new',
    },
    {
      id: 'account',
      done: setup.account,
      title: t('console.overview.setup.account'),
      body: t('console.overview.setup.account.body'),
      to: '/accounts/new',
    },
    {
      id: 'users',
      done: setup.users,
      title: t('console.overview.setup.users'),
      body: t('console.overview.setup.users.body'),
      to: '/users?add=1',
    },
    {
      id: 'assign',
      done: setup.assignment,
      title: t('console.overview.setup.assign'),
      body: t('console.overview.setup.assign.body'),
      to: '/accounts',
    },
    {
      id: 'app',
      done: setup.app_signed_in,
      title: t('console.overview.setup.app'),
      body: t('console.overview.setup.app.body'),
      to: null,
    },
  ];
}

function isFreshInstall(overview: Overview): boolean {
  return !overview.setup.sip_server && !overview.setup.account && !overview.setup.users;
}

interface OverviewProps {
  overview: Overview;
}

function Tiles({ overview }: OverviewProps) {
  const tiles = [
    {
      id: 'users',
      to: '/users',
      label: t('console.overview.users'),
      value: overview.users.total,
      meta: t('console.overview.users.meta', {
        n: overview.users.disabled,
        m: overview.users.locked,
      }),
    },
    {
      id: 'devices',
      to: '/devices',
      label: t('console.overview.devices'),
      value: overview.devices.active,
      meta: t('console.overview.devices.meta', { n: overview.devices.seen_today }),
    },
    {
      id: 'accounts',
      to: '/accounts',
      label: t('console.overview.accounts'),
      value: overview.accounts.total,
      meta: t('console.overview.accounts.meta', { n: overview.accounts.unassigned }),
    },
    {
      id: 'failed',
      to: '/audit',
      label: t('console.overview.failed'),
      value: overview.failed_sign_ins.count,
      meta: t('console.overview.failed.meta', { n: overview.failed_sign_ins.addresses }),
    },
  ];
  return (
    <div className="tiles">
      {tiles.map((tile) => (
        <Link key={tile.id} className="card tile link-plain" to={tile.to}>
          <span className="tile-label">{tile.label}</span>
          <span className="tile-value">{tile.value}</span>
          <span className="tile-meta">{tile.meta}</span>
        </Link>
      ))}
    </div>
  );
}

function OverviewContent({ overview }: OverviewProps) {
  if (isFreshInstall(overview)) {
    return (
      <section className="card card-pad stack" aria-labelledby="ov-setup">
        <div>
          <h2 id="ov-setup" className="section-title">
            {t('console.overview.setup.title')}
          </h2>
          <p className="hint">{t('console.overview.setup.desc')}</p>
        </div>
        <ol className="checklist">
          {setupSteps(overview).map((step) => (
            <li key={step.id} className={step.done ? 'done' : undefined}>
              <div>
                <strong>{step.title}</strong>
                <p>{step.body}</p>
              </div>
              {step.done ? (
                <span className="visually-hidden">{t('console.overview.setup.done')}</span>
              ) : step.to === null ? null : (
                <LinkButton size="sm" to={step.to}>
                  {t('console.overview.setup.start')}
                </LinkButton>
              )}
            </li>
          ))}
        </ol>
      </section>
    );
  }
  return (
    <>
      <Tiles overview={overview} />
      <div className="two-col">
        <section className="card" aria-labelledby="ov-att">
          <div className="card-head">
            <h2 id="ov-att">{t('console.overview.attention')}</h2>
            <span className="counter counter-neutral">{overview.attention.length}</span>
          </div>
          {overview.attention.length === 0 ? (
            <p className="panel-empty">{t('console.overview.attention.none')}</p>
          ) : (
            <ul className="attention">
              {overview.attention.map((item) => {
                const text = attentionText(item);
                return (
                  <li key={`${item.kind}-${item.link.id ?? 'all'}`}>
                    <span className={item.severity === 'danger' ? 'danger-text' : 'warn-text'}>
                      <Icon name={ATTENTION_ICONS[item.kind]} />
                    </span>
                    <div>
                      <strong>{text.title}</strong>
                      <span className="muted">{text.body}</span>
                    </div>
                    <LinkButton size="sm" to={text.to}>
                      {t('console.common.open')}
                    </LinkButton>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
        <div className="stack">
          <Card title={t('console.overview.server')}>
            <div className="card-body">
              <dl className="dl">
                <dt>{t('console.overview.server.version')}</dt>
                <dd className="num">{overview.server.version}</dd>
                <dt>{t('console.overview.server.address')}</dt>
                <dd className="mono">{overview.server.address}</dd>
                <dt>{t('console.overview.server.mode')}</dt>
                <dd>
                  {overview.server.dev_mode ? (
                    <Badge tone="dev">{t('console.overview.server.mode.dev')}</Badge>
                  ) : (
                    t('console.overview.server.mode.prod')
                  )}
                </dd>
                <dt>{t('console.nav.methods')}</dt>
                <dd>{formatList(overview.enabled_methods)}</dd>
              </dl>
            </div>
          </Card>
          <Card
            title={t('console.user.activity')}
            actions={<Link to="/audit">{t('console.overview.audit_all')}</Link>}
          >
            {overview.recent_activity.length === 0 ? (
              <p className="panel-empty">{t('console.overview.activity.empty')}</p>
            ) : (
              <ul className="list">
                {overview.recent_activity.map((entry) => (
                  <li className="list-row" key={entry.id}>
                    <span className="num muted min-w-76">{formatTime(entry.time)}</span>
                    <span className="flex-1">
                      {entry.actor.type === 'user' ? `${auditActorLabel(entry)} ` : ''}
                      {auditActionLabel(entry)}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </Card>
        </div>
      </div>
    </>
  );
}

function OverviewLoading() {
  return (
    <div aria-busy="true">
      <p className="visually-hidden" role="status">
        {t('console.overview.loading')}
      </p>
      <div className="tiles">
        {[0, 1, 2, 3].map((index) => (
          <div className="card tile" key={index}>
            <Skeleton width="60%" />
            <Skeleton width="40%" height={28} large />
            <Skeleton width="70%" />
          </div>
        ))}
      </div>
    </div>
  );
}

export function OverviewPage() {
  usePageTitle(t('console.overview.title'));
  const api = useApi();
  const overview = useResource('overview', () => api.getOverview());
  return (
    <>
      <PageHead
        title={t('console.overview.title')}
        description={t('console.overview.description')}
      />
      {overview.data !== null ? (
        <OverviewContent overview={overview.data} />
      ) : overview.status === 'error' && errorCode(overview.error) === 'not_found' ? (
        <EmptyState
          icon="dashboard"
          title={t('console.overview.unavailable.title')}
          body={t('console.overview.unavailable.body')}
          actions={
            <LinkButton variant="primary" icon="users" to="/users">
              {t('console.overview.unavailable.action')}
            </LinkButton>
          }
        />
      ) : overview.status === 'error' ? (
        <ErrorState
          title={t('console.overview.error.title')}
          error={overview.error}
          onRetry={overview.reload}
        />
      ) : (
        <OverviewLoading />
      )}
    </>
  );
}

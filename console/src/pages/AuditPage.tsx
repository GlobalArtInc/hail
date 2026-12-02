import { Fragment, useState } from 'react';
import type { AuditCategory, AuditEntry, AuditPeriod, AuditResult } from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { auditActionLabel, auditActorLabel, auditTargetLabel } from '../audit';
import { Button, IconButton } from '../components/Button';
import { Badge, EmptyState, ErrorState, PageHead, TableSkeleton } from '../components/Display';
import { DiffView } from '../components/DiffView';
import { Icon } from '../components/Icon';
import { Pagination } from '../components/Pagination';
import { SearchField } from '../components/SearchField';
import { Select } from '../components/Select';
import { TextField } from '../components/TextField';
import { formatDateTimeSeconds, timeZoneLabel } from '../format';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { parseChoice, useUrlFilters, useUrlText } from '../hooks/useUrlState';
import { t } from '../i18n';

const PAGE_SIZE = 50;

type PeriodChoice = AuditPeriod | 'custom';

const PERIODS: readonly PeriodChoice[] = ['24h', '7d', '30d', 'custom'];
const DEFAULT_PERIOD: PeriodChoice = '7d';
const CATEGORIES: readonly AuditCategory[] = [
  'sign_in',
  'devices',
  'credentials',
  'admin',
  'server',
];
const RESULTS: readonly AuditResult[] = ['ok', 'fail'];

function toIso(local: string): string | undefined {
  if (local === '') {
    return undefined;
  }
  const parsed = new Date(local);
  return Number.isNaN(parsed.getTime()) ? undefined : parsed.toISOString();
}

function zoneOf(entry: AuditEntry): string {
  return timeZoneLabel(new Date(entry.time));
}

interface ResultCellProps {
  entry: AuditEntry;
}

function ResultCell({ entry }: ResultCellProps) {
  if (entry.action === 'dev_mode_enabled') {
    return <Badge tone="dev">{t('common.dev.badge')}</Badge>;
  }
  return entry.result === 'ok' ? (
    <Badge tone="success" icon="check">
      {t('console.audit.result.ok')}
    </Badge>
  ) : (
    <Badge tone="danger" icon="circle-alert">
      {t('console.audit.result.fail')}
    </Badge>
  );
}

export function AuditPage() {
  usePageTitle(t('console.audit.title'));
  const api = useApi();
  const filters = useUrlFilters();
  const [search, setSearch] = useUrlText('q');
  const period = parseChoice(filters.value('period'), PERIODS) ?? DEFAULT_PERIOD;
  const from = filters.value('from');
  const to = filters.value('to');
  const query = filters.value('q');
  const category = parseChoice(filters.value('category'), CATEGORIES);
  const result = parseChoice(filters.value('result'), RESULTS);
  const [expanded, setExpanded] = useState<ReadonlySet<string> | null>(null);
  const pager = filters.pager;
  const scope = `${period}|${from}|${to}|${query}|${category ?? ''}|${result ?? ''}`;
  const audit = useResource(
    `audit|${scope}|${pager.cursor ?? ''}`,
    () => {
      const fromIso = toIso(from);
      const toValue = toIso(to);
      return api.listAudit({
        ...(period === 'custom' ? {} : { period }),
        ...(period === 'custom' && fromIso !== undefined ? { from: fromIso } : {}),
        ...(period === 'custom' && toValue !== undefined ? { to: toValue } : {}),
        q: query,
        ...(category === undefined ? {} : { category }),
        ...(result === undefined ? {} : { result }),
        limit: PAGE_SIZE,
        ...(pager.cursor === undefined ? {} : { cursor: pager.cursor }),
      });
    },
    { keepPrevious: true },
  );
  const page = audit.data;
  const newest = page?.items[0];
  const pageZone = newest === undefined ? timeZoneLabel() : zoneOf(newest);
  const firstWithDiff = page?.items.find((entry) => entry.details.diff.length > 0)?.id;

  const isOpen = (id: string): boolean =>
    expanded === null ? id === firstWithDiff : expanded.has(id);

  const toggle = (id: string): void => {
    const current = new Set(expanded ?? (firstWithDiff === undefined ? [] : [firstWithDiff]));
    if (current.has(id)) {
      current.delete(id);
    } else {
      current.add(id);
    }
    setExpanded(current);
  };

  const clear = (): void => {
    filters.set({ period: '', from: '', to: '', q: '', category: '', result: '' });
  };

  return (
    <>
      <PageHead title={t('console.audit.title')} description={t('console.audit.description')} />
      <div className="toolbar" role="search">
        <Select
          label={t('console.audit.filter.period')}
          hideLabel
          value={period}
          onChange={(event) => {
            const chosen = parseChoice(event.target.value, PERIODS) ?? DEFAULT_PERIOD;
            filters.set({ period: chosen === DEFAULT_PERIOD ? '' : chosen });
          }}
          options={[
            { value: '24h', label: t('console.audit.period.24h') },
            { value: '7d', label: t('console.audit.period.7d') },
            { value: '30d', label: t('console.audit.period.30d') },
            { value: 'custom', label: t('console.audit.period.custom') },
          ]}
        />
        {period === 'custom' ? (
          <>
            <TextField
              type="datetime-local"
              label={t('console.audit.filter.from')}
              value={from}
              onChange={(event) => {
                filters.set({ from: event.target.value });
              }}
            />
            <TextField
              type="datetime-local"
              label={t('console.audit.filter.to')}
              value={to}
              onChange={(event) => {
                filters.set({ to: event.target.value });
              }}
            />
          </>
        ) : null}
        <SearchField
          label={t('console.audit.filter.actor')}
          value={search}
          onValueChange={setSearch}
        />
        <Select
          label={t('console.audit.filter.action')}
          hideLabel
          value={category ?? ''}
          onChange={(event) => {
            filters.set({ category: parseChoice(event.target.value, CATEGORIES) ?? '' });
          }}
          options={[
            { value: '', label: t('console.audit.filter.any_action') },
            { value: 'sign_in', label: t('console.audit.filter.sign_in') },
            { value: 'devices', label: t('console.audit.filter.devices') },
            { value: 'credentials', label: t('console.audit.filter.credentials') },
            { value: 'admin', label: t('console.audit.filter.admin') },
            { value: 'server', label: t('console.audit.filter.server') },
          ]}
        />
        <Select
          label={t('console.audit.col.result')}
          hideLabel
          value={result ?? ''}
          onChange={(event) => {
            filters.set({ result: parseChoice(event.target.value, RESULTS) ?? '' });
          }}
          options={[
            { value: '', label: t('console.audit.filter.any_result') },
            { value: 'ok', label: t('console.audit.result.ok') },
            { value: 'fail', label: t('console.audit.result.fail') },
          ]}
        />
      </div>
      {page === null ? (
        audit.status === 'error' ? (
          <ErrorState
            title={t('console.audit.error.title')}
            error={audit.error}
            onRetry={audit.reload}
          />
        ) : (
          <TableSkeleton label={t('console.audit.loading')} columns={6} rows={8} />
        )
      ) : page.items.length === 0 ? (
        <EmptyState
          icon="file"
          title={t('console.audit.empty.title')}
          body={t('console.audit.empty.body')}
          actions={<Button onClick={clear}>{t('console.common.clear_filters')}</Button>}
        />
      ) : (
        <>
          <div className="table-wrap" aria-busy={audit.refreshing ? 'true' : undefined}>
            <table className="table table-cards">
              <caption className="visually-hidden">{t('console.audit.title')}</caption>
              <thead>
                <tr>
                  <th scope="col" aria-sort="descending">
                    <span className="sort-label">
                      {t('console.audit.col.time')}
                      <Icon name="sort-desc" size="sm" />
                    </span>
                  </th>
                  <th scope="col">{t('console.audit.col.actor')}</th>
                  <th scope="col">{t('console.audit.col.action')}</th>
                  <th scope="col">{t('console.audit.col.target')}</th>
                  <th scope="col">{t('console.audit.col.source')}</th>
                  <th scope="col">{t('console.audit.col.result')}</th>
                </tr>
              </thead>
              <tbody>
                {page.items.map((entry) => {
                  const open = isOpen(entry.id);
                  const panelId = `audit-detail-${entry.id}`;
                  return (
                    <Fragment key={entry.id}>
                      <tr>
                        <td className="cell-primary num">
                          <div className="row">
                            <IconButton
                              icon={open ? 'chevron-down' : 'chevron-right'}
                              label={t('console.audit.details')}
                              aria-expanded={open}
                              aria-controls={panelId}
                              onClick={() => {
                                toggle(entry.id);
                              }}
                            />
                            <span>{formatDateTimeSeconds(entry.time)}</span>
                            {zoneOf(entry) === pageZone ? null : (
                              <span className="muted">{zoneOf(entry)}</span>
                            )}
                          </div>
                        </td>
                        <td data-label={t('console.audit.col.actor')}>
                          {entry.actor.type === 'user' ? (
                            auditActorLabel(entry)
                          ) : (
                            <span className="muted">{auditActorLabel(entry)}</span>
                          )}
                        </td>
                        <td data-label={t('console.audit.col.action')}>
                          <div className="audit-action">
                            <span>{auditActionLabel(entry)}</span>
                            <code>{entry.action}</code>
                          </div>
                        </td>
                        <td data-label={t('console.audit.col.target')}>
                          {auditTargetLabel(entry)}
                        </td>
                        <td data-label={t('console.audit.col.source')} className="mono">
                          {entry.source_ip ?? '—'}
                        </td>
                        <td data-label={t('console.audit.col.result')}>
                          <ResultCell entry={entry} />
                        </td>
                      </tr>
                      {open ? (
                        <tr className="audit-detail" id={panelId}>
                          <td colSpan={6}>
                            <div className="stack">
                              <DiffView rows={entry.details.diff} />
                              <p className="hint">
                                {t('console.audit.diff.secrets')}
                                {entry.request_id === null
                                  ? ''
                                  : ` · ${t('console.audit.request', { id: entry.request_id })}`}
                              </p>
                            </div>
                          </td>
                        </tr>
                      ) : null}
                    </Fragment>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination
            summary={t('console.audit.page_info', { count: PAGE_SIZE, tz: pageZone })}
            previousLabel={t('console.audit.newer')}
            nextLabel={t('console.audit.older')}
            hasPrevious={pager.hasPrevious}
            hasNext={page.next_cursor !== null}
            onPrevious={pager.previous}
            onNext={() => {
              if (page.next_cursor !== null) {
                pager.next(page.next_cursor);
              }
            }}
          />
        </>
      )}
    </>
  );
}

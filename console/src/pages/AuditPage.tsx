import { Fragment, useState } from 'react';
import { useSearchParams } from 'react-router';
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
import { useCursorPager } from '../hooks/useCursorPager';
import { useDebounced } from '../hooks/useDebounced';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';

const PAGE_SIZE = 50;

type PeriodChoice = AuditPeriod | 'custom';

function toIso(local: string): string | undefined {
  if (local === '') {
    return undefined;
  }
  const parsed = new Date(local);
  return Number.isNaN(parsed.getTime()) ? undefined : parsed.toISOString();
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
  const [params] = useSearchParams();
  const [period, setPeriod] = useState<PeriodChoice>('7d');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [search, setSearch] = useState(params.get('q') ?? '');
  const [category, setCategory] = useState('');
  const [result, setResult] = useState('');
  const [expanded, setExpanded] = useState<ReadonlySet<string> | null>(null);
  const debounced = useDebounced(search);
  const scope = `${period}|${from}|${to}|${debounced}|${category}|${result}`;
  const pager = useCursorPager(scope);
  const audit = useResource(
    `audit|${scope}|${pager.cursor ?? ''}`,
    () => {
      const fromIso = toIso(from);
      const toValue = toIso(to);
      return api.listAudit({
        ...(period === 'custom' ? {} : { period }),
        ...(period === 'custom' && fromIso !== undefined ? { from: fromIso } : {}),
        ...(period === 'custom' && toValue !== undefined ? { to: toValue } : {}),
        q: debounced,
        ...(category === '' ? {} : { category: category as AuditCategory }),
        ...(result === '' ? {} : { result: result as AuditResult }),
        limit: PAGE_SIZE,
        ...(pager.cursor === undefined ? {} : { cursor: pager.cursor }),
      });
    },
    { keepPrevious: true },
  );
  const page = audit.data;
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
    setPeriod('7d');
    setFrom('');
    setTo('');
    setSearch('');
    setCategory('');
    setResult('');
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
            setPeriod(event.target.value as PeriodChoice);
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
                setFrom(event.target.value);
              }}
            />
            <TextField
              type="datetime-local"
              label={t('console.audit.filter.to')}
              value={to}
              onChange={(event) => {
                setTo(event.target.value);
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
          value={category}
          onChange={(event) => {
            setCategory(event.target.value);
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
          value={result}
          onChange={(event) => {
            setResult(event.target.value);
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
            <table className="table table-cards" aria-label={t('console.audit.title')}>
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
            summary={t('console.audit.page_info', { count: PAGE_SIZE, tz: timeZoneLabel() })}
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

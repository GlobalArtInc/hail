import { useEffect, useState } from 'react';
import { useActions, useBackend, useSnapshot } from '../../backend/react';
import type { HistoryEntry } from '../../backend/types';
import {
  Banner,
  Button,
  EmptyState,
  Segmented,
  SearchField,
  Sheet,
  SkeletonList,
} from '../../design';
import { useLocale, useT } from '../../i18n/react';
import { hrefFor } from '../../router/route';
import { MainFrame } from '../../shell/MainFrame';
import { HistoryRow } from '../lookup/HistoryRow';
import { MAX_QUERY_CHARS, QUERY_DEBOUNCE_MS, normaliseQuery } from '../lookup/query';
import { useDebounced } from '../lookup/useDebounced';
import { useHistoryList } from '../lookup/useHistoryList';
import { useCallTarget } from './useCallTarget';

type RecentsFilter = 'all' | 'missed';

interface DayGroup {
  readonly key: number;
  readonly entries: readonly HistoryEntry[];
}

const DAY_MS = 86_400_000;

function startOfDay(ms: number): number {
  const date = new Date(ms);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

function groupByDay(entries: readonly HistoryEntry[]): readonly DayGroup[] {
  const groups: DayGroup[] = [];
  for (const entry of entries) {
    const key = startOfDay(entry.startedAtMs);
    const last = groups[groups.length - 1];
    if (last?.key === key) {
      groups[groups.length - 1] = { key, entries: [...last.entries, entry] };
    } else {
      groups.push({ key, entries: [entry] });
    }
  }
  return groups;
}

export function Recents() {
  const t = useT();
  const locale = useLocale();
  const backend = useBackend();
  const snapshot = useSnapshot();
  const actions = useActions();
  const target = useCallTarget();
  const [filter, setFilter] = useState<RecentsFilter>('all');
  const [confirming, setConfirming] = useState(false);
  const [typed, setTyped] = useState('');

  const query = normaliseQuery(useDebounced(typed, QUERY_DEBOUNCE_MS));
  const list = useHistoryList(backend, query === '' ? null : query, snapshot.history);
  const { view } = list;

  const unseen = snapshot.newMissedCount;
  useEffect(() => {
    if (unseen > 0) {
      actions.markHistorySeen();
    }
  }, [unseen, actions]);

  const visible =
    filter === 'missed' ? view.entries.filter((entry) => entry.outcome === 'missed') : view.entries;
  const groups = groupByDay(visible);
  const today = startOfDay(snapshot.nowMs);

  const dayLabel = (key: number): string => {
    if (key === today) {
      return t('app.recents.today');
    }
    if (key === today - DAY_MS) {
      return t('app.recents.yesterday');
    }
    return new Intl.DateTimeFormat(locale, { dateStyle: 'medium' }).format(key);
  };

  const search = (
    <SearchField
      compact
      label={t('app.recents.search')}
      value={typed}
      maxLength={MAX_QUERY_CHARS}
      autoComplete="off"
      spellCheck={false}
      onChange={(event) => {
        setTyped(event.target.value);
      }}
    />
  );

  const accountLabel = (accountId: string): string =>
    snapshot.accounts.find((account) => account.id === accountId)?.label ?? '';

  let content;
  if (view.problem === 'load' && view.entries.length === 0) {
    content = (
      <EmptyState
        error
        icon="circle-alert"
        title={t('app.recents.error.title')}
        body={t('app.recents.error.body')}
        actions={
          <Button variant="primary" onClick={list.retry}>
            {t('app.retry')}
          </Button>
        }
      />
    );
  } else if (!view.loaded && view.entries.length === 0) {
    content = <SkeletonList label={t('app.recents.loading')} />;
  } else if (view.entries.length === 0) {
    content =
      query === '' ? (
        <EmptyState
          icon="clock"
          title={t('app.recents.empty.title')}
          body={t('app.recents.empty.body')}
          actions={
            <a className="btn" href={hrefFor('keypad')}>
              {t('app.recents.empty.action')}
            </a>
          }
        />
      ) : (
        <EmptyState
          icon="search"
          title={t('app.recents.search.empty.title', { query })}
          body={t('app.recents.search.empty.body')}
        />
      );
  } else {
    content = (
      <>
        <div className="seg-bar">
          <Segmented
            label={t('app.recents.filter')}
            name="recents-filter"
            value={filter}
            options={[
              { value: 'all', label: t('app.recents.all') },
              { value: 'missed', label: t('app.recents.missed') },
            ]}
            onChange={(value) => {
              setFilter(value === 'missed' ? 'missed' : 'all');
            }}
          />
          <span className="spacer" />
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setConfirming(true);
            }}
          >
            {t('app.recents.clear')}
          </Button>
        </div>
        {view.problem === 'delete' ? (
          <div className="dir-problem">
            <Banner
              tone="warning"
              icon="circle-alert"
              role="alert"
              title={t('app.recents.delete.failed')}
              actions={
                <Button size="sm" onClick={list.dismiss}>
                  {t('error.dismiss')}
                </Button>
              }
            />
          </div>
        ) : null}
        {groups.length === 0 && view.nextCursor === null ? (
          <EmptyState
            icon="clock"
            title={t('app.recents.missed.empty.title')}
            body={t('app.recents.missed.empty.body')}
          />
        ) : (
          groups.map((group) => (
            <section key={group.key}>
              <p className="day">{dayLabel(group.key)}</p>
              <ul>
                {group.entries.map((entry) => (
                  <HistoryRow
                    key={entry.id}
                    entry={entry}
                    accountLabel={accountLabel(entry.accountId)}
                    callable={target.callable(entry.accountId)}
                    unavailable={target.block(entry.accountId) === 'account-unavailable'}
                    onCall={() => {
                      target.call(entry.party, entry.accountId);
                    }}
                    onRemove={() => {
                      list.remove(entry.id);
                    }}
                  />
                ))}
              </ul>
            </section>
          ))
        )}
        {view.problem === 'more' || view.problem === 'load' ? (
          <div className="dir-problem">
            <Banner
              tone="warning"
              icon="circle-alert"
              role="alert"
              title={t('app.recents.error.title')}
              actions={
                <Button size="sm" onClick={list.retry}>
                  {t('app.retry')}
                </Button>
              }
            />
          </div>
        ) : null}
        {view.nextCursor !== null && view.problem === null ? (
          <div className="dir-more">
            <Button size="sm" busy={view.loading} onClick={list.more}>
              {t('app.recents.more')}
            </Button>
          </div>
        ) : null}
      </>
    );
  }

  return (
    <MainFrame route="recents" title={t('app.nav.recents')} toolbar={search}>
      {content}
      {confirming ? (
        <Sheet
          role="alertdialog"
          title={t('app.recents.clear.title')}
          description={t('app.recents.clear.body')}
          onClose={() => {
            setConfirming(false);
          }}
          footer={
            <>
              <Button
                data-autofocus
                onClick={() => {
                  setConfirming(false);
                }}
              >
                {t('app.cancel')}
              </Button>
              <Button
                variant="danger"
                onClick={() => {
                  actions.clearHistory();
                  setConfirming(false);
                }}
              >
                {t('app.recents.clear.confirm')}
              </Button>
            </>
          }
        />
      ) : null}
    </MainFrame>
  );
}

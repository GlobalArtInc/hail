import { useEffect, useState } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import type { HistoryEntry } from '../../backend/types';
import { Button, EmptyState, Icon, IconButton, Segmented, Sheet } from '../../design';
import { formatClock, formatDuration } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';
import { hrefFor } from '../../router/route';
import { MainFrame } from '../../shell/MainFrame';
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
  const groups = new Map<number, HistoryEntry[]>();
  for (const entry of entries) {
    const key = startOfDay(entry.startedAtMs);
    groups.set(key, [...(groups.get(key) ?? []), entry]);
  }
  return [...groups.entries()]
    .sort(([left], [right]) => right - left)
    .map(([key, list]) => ({
      key,
      entries: [...list].sort((left, right) => right.startedAtMs - left.startedAtMs),
    }));
}

export function Recents() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const target = useCallTarget();
  const [filter, setFilter] = useState<RecentsFilter>('all');
  const [confirming, setConfirming] = useState(false);

  useEffect(
    () => () => {
      actions.markHistorySeen();
    },
    [actions],
  );

  const visible =
    filter === 'missed'
      ? snapshot.history.filter((entry) => entry.outcome === 'missed')
      : snapshot.history;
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

  return (
    <MainFrame route="recents" title={t('app.nav.recents')}>
      {snapshot.history.length === 0 ? (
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
          {groups.length === 0 ? (
            <EmptyState
              icon="clock"
              title={t('app.recents.empty.title')}
              body={t('app.recents.empty.body')}
            />
          ) : (
            groups.map((group) => (
              <section key={group.key}>
                <p className="day">{dayLabel(group.key)}</p>
                <ul>
                  {group.entries.map((entry) => (
                    <RecentRow
                      key={entry.id}
                      entry={entry}
                      accountLabel={
                        snapshot.accounts.find((account) => account.id === entry.accountId)
                          ?.label ?? ''
                      }
                      callable={target.callable}
                      onCall={() => {
                        target.call(entry.party);
                      }}
                    />
                  ))}
                </ul>
              </section>
            ))
          )}
        </>
      )}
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

interface RecentRowProps {
  readonly entry: HistoryEntry;
  readonly accountLabel: string;
  readonly callable: boolean;
  readonly onCall: () => void;
}

function RecentRow({ entry, accountLabel, callable, onCall }: RecentRowProps) {
  const t = useT();
  const locale = useLocale();
  const missed = entry.outcome === 'missed';
  const name = entry.party.name ?? entry.party.number;
  const where =
    entry.party.extension === null
      ? entry.party.name === null
        ? null
        : entry.party.number
      : t('app.directory.ext', { ext: entry.party.extension });
  const outcome =
    entry.outcome === 'missed'
      ? t('app.recents.missed')
      : entry.outcome === 'no-answer'
        ? t('app.recents.no_answer')
        : formatDuration(entry.durationSeconds, locale);
  const directionLabel =
    entry.outcome === 'missed'
      ? t('app.recents.missed')
      : entry.outcome === 'no-answer'
        ? t('app.recents.no_answer')
        : entry.direction === 'incoming'
          ? t('app.recents.incoming')
          : t('app.recents.outgoing');
  return (
    <li className={`rec${missed ? ' missed' : ''}`}>
      <span className="dir">
        <Icon
          name={entry.direction === 'incoming' ? 'arrow-down-left' : 'arrow-up-right'}
          size="sm"
        />
        <span className="visually-hidden">{directionLabel}</span>
      </span>
      <div>
        <strong>{name}</strong>
        <span>
          {where === null ? '' : `${where} · `}
          {accountLabel}
        </span>
      </div>
      <span className="when">
        {formatClock(entry.startedAtMs, locale)}
        <br />
        {outcome}
      </span>
      <div className="row row-tight">
        <IconButton
          icon="phone"
          size="sm"
          disabled={!callable}
          label={
            entry.party.name === null
              ? t('app.call_number', { number: entry.party.number })
              : t('app.call_person', { name: entry.party.name })
          }
          onClick={onCall}
        />
        <IconButton icon="info" size="sm" label={t('app.recents.info')} />
      </div>
    </li>
  );
}

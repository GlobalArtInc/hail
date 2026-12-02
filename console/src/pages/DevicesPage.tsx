import { useState } from 'react';
import { Link } from 'react-router';
import type { Device } from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { Button } from '../components/Button';
import {
  Avatar,
  Badge,
  Banner,
  EmptyState,
  ErrorState,
  PageHead,
  TableSkeleton,
} from '../components/Display';
import { Pagination } from '../components/Pagination';
import { SearchField } from '../components/SearchField';
import { Select } from '../components/Select';
import { DataTable } from '../components/Table';
import type { Column } from '../components/Table';
import { RevokeDeviceDialog, deviceName } from '../components/UserDialogs';
import { formatDateTime, formatDayMonth } from '../format';
import { useCursorPager } from '../hooks/useCursorPager';
import { useDebounced } from '../hooks/useDebounced';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import { platformLabel } from '../labels';

const PAGE_SIZE = 25;

export function DevicesPage() {
  usePageTitle(t('console.devices.title'));
  const api = useApi();
  const [search, setSearch] = useState('');
  const [status, setStatus] = useState('active');
  const [platform, setPlatform] = useState('');
  const [revoking, setRevoking] = useState<Device | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const debounced = useDebounced(search);
  const scope = `${debounced}|${status}|${platform}`;
  const pager = useCursorPager(scope);
  const devices = useResource(
    `devices|${scope}|${pager.cursor ?? ''}`,
    () =>
      api.listDevices({
        q: debounced,
        ...(status === 'active' || status === 'revoked' ? { status } : {}),
        platform,
        limit: PAGE_SIZE,
        ...(pager.cursor === undefined ? {} : { cursor: pager.cursor }),
      }),
    { keepPrevious: true },
  );
  const page = devices.data;
  const filtersActive = debounced !== '' || platform !== '' || status === 'revoked';
  const total = page?.total ?? 0;
  const from = pager.index * PAGE_SIZE + 1;
  const to = from + (page?.items.length ?? 0) - 1;
  const isEmpty = page !== null && total === 0 && !filtersActive;

  const columns: Column<Device>[] = [
    {
      id: 'device',
      header: t('console.devices.col.user_device'),
      primary: true,
      cell: (device) => (
        <div className="row">
          <Avatar name={device.user.display_name} />
          <div className="cell-main">
            <Link to={`/users/${device.user.id}`}>{device.user.display_name}</Link>
            <span className="muted">{deviceName(device)}</span>
          </div>
        </div>
      ),
    },
    {
      id: 'platform',
      header: t('console.devices.col.platform'),
      cell: (device) =>
        `${platformLabel(device.platform)}${device.os_version === null ? '' : ` ${device.os_version}`}`,
    },
    {
      id: 'version',
      header: t('console.devices.col.version'),
      numeric: true,
      cell: (device) => device.app_version,
    },
    {
      id: 'seen',
      header: t('console.devices.col.last_seen'),
      numeric: true,
      sorted: 'descending',
      cell: (device) => formatDateTime(device.last_seen),
    },
    {
      id: 'status',
      header: t('console.devices.col.status'),
      cell: (device) =>
        device.status === 'active' ? (
          <Badge tone="success" icon="check">
            {t('console.status.active')}
          </Badge>
        ) : (
          <Badge icon="x">{t('console.status.revoked')}</Badge>
        ),
    },
    {
      id: 'actions',
      header: t('console.common.actions'),
      actions: true,
      cell: (device) =>
        device.status === 'active' ? (
          <Button
            size="sm"
            variant="danger-ghost"
            onClick={() => {
              setNotice(null);
              setRevoking(device);
            }}
          >
            {t('console.devices.revoke')}
          </Button>
        ) : (
          <span className="muted">
            {t('console.devices.revoked_by', {
              who: device.revoked_by?.display_name ?? t('console.audit.actor.system'),
              when: device.revoked_at === null ? '' : formatDayMonth(device.revoked_at),
            })}
          </span>
        ),
    },
  ];

  return (
    <>
      <PageHead title={t('console.devices.title')} description={t('console.devices.description')} />
      {notice === null ? null : (
        <Banner tone="success" role="status" className="mb-4">
          <span>{notice}</span>
        </Banner>
      )}
      {devices.status === 'error' && page === null ? (
        <ErrorState
          title={t('console.devices.error.title')}
          error={devices.error}
          onRetry={devices.reload}
        />
      ) : isEmpty ? (
        <EmptyState
          icon="laptop"
          title={t('console.devices.empty.title')}
          body={t('console.devices.empty.body')}
        />
      ) : (
        <>
          <div className="toolbar" role="search">
            <SearchField
              label={t('console.devices.search')}
              value={search}
              onValueChange={setSearch}
            />
            <Select
              label={t('console.devices.col.status')}
              hideLabel
              value={status}
              onChange={(event) => {
                setStatus(event.target.value);
              }}
              options={[
                { value: 'active', label: t('console.devices.filter.active') },
                { value: 'all', label: t('console.devices.filter.all') },
                { value: 'revoked', label: t('console.status.revoked') },
              ]}
            />
            <Select
              label={t('console.devices.col.platform')}
              hideLabel
              value={platform}
              onChange={(event) => {
                setPlatform(event.target.value);
              }}
              options={[
                { value: '', label: t('console.devices.filter.any_platform') },
                { value: 'macos', label: t('console.devices.platform.macos') },
                { value: 'linux', label: t('console.devices.platform.linux') },
                { value: 'windows', label: t('console.devices.platform.windows') },
                { value: 'ios', label: t('console.devices.platform.ios') },
                { value: 'android', label: t('console.devices.platform.android') },
              ]}
            />
            <span className="toolbar-count" role="status">
              {page === null ? '' : t('console.devices.count', { count: total })}
            </span>
          </div>
          {page === null ? (
            <TableSkeleton label={t('console.devices.loading')} columns={6} />
          ) : page.items.length === 0 ? (
            <EmptyState
              icon="search"
              title={t('console.common.noresults.title')}
              body={t('console.common.noresults.body')}
              actions={
                <Button
                  onClick={() => {
                    setSearch('');
                    setStatus('active');
                    setPlatform('');
                  }}
                >
                  {t('console.common.clear_filters')}
                </Button>
              }
            />
          ) : (
            <>
              <DataTable
                label={t('console.devices.title')}
                rows={page.items}
                rowKey={(device) => device.id}
                columns={columns}
                rowClassName={(device) => (device.status === 'revoked' ? 'row-muted' : undefined)}
                busy={devices.refreshing}
              />
              <Pagination
                summary={t('console.common.range', { from, to, total })}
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
      )}
      {revoking === null ? null : (
        <RevokeDeviceDialog
          device={revoking}
          onClose={() => {
            setRevoking(null);
          }}
          onDone={(device) => {
            setRevoking(null);
            setNotice(
              t('console.devices.revoked_toast', {
                device: deviceName(device),
                name: device.user.display_name,
              }),
            );
            devices.reload();
          }}
        />
      )}
    </>
  );
}

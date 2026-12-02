import { Link } from 'react-router';
import type { SipServerSummary, Srtp, Transport } from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { LinkButton } from '../components/Button';
import { Badge, EmptyState, ErrorState, PageHead, TableSkeleton } from '../components/Display';
import { DataTable } from '../components/Table';
import type { Column } from '../components/Table';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import type { MessageKey } from '../i18n';

const TRANSPORT_KEYS: Record<Transport, MessageKey> = {
  auto: 'console.sip.transport.auto',
  udp: 'console.sip.transport.udp',
  tcp: 'console.sip.transport.tcp',
  tls: 'console.sip.transport.tls',
};

const SRTP_KEYS: Record<Srtp, MessageKey> = {
  off: 'console.sip.srtp.off',
  optional: 'console.sip.srtp.optional',
  required: 'console.sip.srtp.required',
};

export function transportLabel(transport: Transport): string {
  return t(TRANSPORT_KEYS[transport]);
}

export function srtpLabel(srtp: Srtp): string {
  return t(SRTP_KEYS[srtp]);
}

interface ServerCellProps {
  server: SipServerSummary;
}

function TransportCell({ server }: ServerCellProps) {
  if (server.transport === 'udp' || server.transport === 'tcp') {
    return (
      <Badge tone="warning" icon="alert">
        {t('console.sip.transport.unencrypted', { transport: transportLabel(server.transport) })}
      </Badge>
    );
  }
  return <>{transportLabel(server.transport)}</>;
}

function SrtpCell({ server }: ServerCellProps) {
  if (server.srtp === 'required') {
    return (
      <Badge tone="success" icon="lock">
        {srtpLabel(server.srtp)}
      </Badge>
    );
  }
  if (server.srtp === 'off') {
    return (
      <Badge tone="warning" icon="alert">
        {srtpLabel(server.srtp)}
      </Badge>
    );
  }
  return <Badge>{srtpLabel(server.srtp)}</Badge>;
}

export function SipServersPage() {
  usePageTitle(t('console.sip.title'));
  const api = useApi();
  const servers = useResource('sip-servers', () => api.listSipServers({ limit: 100 }));
  const items = servers.data?.items ?? [];

  const columns: Column<SipServerSummary>[] = [
    {
      id: 'server',
      header: t('console.sip.col.server'),
      primary: true,
      sorted: 'ascending',
      cell: (server) => (
        <div className="cell-main">
          <Link to={`/sip-servers/${server.id}`}>{server.label}</Link>
          <span className="mono muted">
            {server.port === null ? server.domain : `${server.domain}:${String(server.port)}`}
          </span>
        </div>
      ),
    },
    {
      id: 'transport',
      header: t('console.sip.col.transport'),
      cell: (server) => <TransportCell server={server} />,
    },
    {
      id: 'srtp',
      header: t('console.sip.col.srtp'),
      cell: (server) => <SrtpCell server={server} />,
    },
    {
      id: 'registration',
      header: t('console.sip.col.registration'),
      numeric: true,
      cell: (server) => t('console.sip.registration.every', { seconds: server.register_expires }),
    },
    {
      id: 'accounts',
      header: t('console.sip.col.accounts'),
      numeric: true,
      cell: (server) => server.account_count,
    },
    {
      id: 'actions',
      header: t('console.common.actions'),
      actions: true,
      cell: (server) => (
        <LinkButton size="sm" to={`/sip-servers/${server.id}`}>
          {t('console.common.edit')}
        </LinkButton>
      ),
    },
  ];

  const addButton = (
    <LinkButton variant="primary" icon="plus" to="/sip-servers/new">
      {t('console.sip.add')}
    </LinkButton>
  );

  return (
    <>
      <PageHead
        title={t('console.sip.title')}
        description={t('console.sip.description')}
        actions={addButton}
      />
      {servers.data === null ? (
        servers.status === 'error' ? (
          <ErrorState
            title={t('console.sip.error.title')}
            error={servers.error}
            onRetry={servers.reload}
          />
        ) : (
          <TableSkeleton label={t('console.sip.loading')} columns={5} rows={3} />
        )
      ) : items.length === 0 ? (
        <EmptyState
          icon="server"
          title={t('console.sip.empty.title')}
          body={t('console.sip.empty.body')}
          actions={addButton}
        />
      ) : (
        <DataTable
          label={t('console.sip.title')}
          rows={items}
          rowKey={(server) => server.id}
          columns={columns}
        />
      )}
    </>
  );
}

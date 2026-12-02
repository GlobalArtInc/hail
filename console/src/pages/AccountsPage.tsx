import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import type {
  Assignment,
  CreateAssignmentRequest,
  FieldError,
  GroupSummary,
  SipAccount,
  SipServerSummary,
  User,
} from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { Button, IconButton, LinkButton } from '../components/Button';
import { Checkbox, Radio } from '../components/Controls';
import { Dialog } from '../components/Dialog';
import {
  Badge,
  Chip,
  EmptyState,
  ErrorState,
  PageHead,
  TableSkeleton,
} from '../components/Display';
import { ErrorBanner } from '../components/ErrorBanner';
import { messagesFor } from '../components/fieldErrors';
import type { FieldMessages } from '../components/fieldErrors';
import { Icon } from '../components/Icon';
import { SidePanel } from '../components/Panels';
import { SearchField } from '../components/SearchField';
import { SecretField } from '../components/SecretField';
import { Select } from '../components/Select';
import { DataTable } from '../components/Table';
import type { Column } from '../components/Table';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import { formatDateTime } from '../format';
import { done, useAction, useIdempotentAction } from '../hooks/useAction';
import { useDebounced } from '../hooks/useDebounced';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import { validateAccountFields } from '../validation/rules';

const MESSAGES: FieldMessages = {
  sip_server_id: 'console.accounts.field.server.required',
  user: 'console.accounts.field.aor.invalid',
  'user:taken': 'console.accounts.field.aor.invalid',
  auth_user: 'console.common.required',
  display_name: 'console.common.required',
  password: 'console.accounts.field.password.required',
};

interface AssignDialogProps {
  account: SipAccount;
  onClose: () => void;
  onAssigned: () => void;
}

function AssignDialog({ account, onClose, onAssigned }: AssignDialogProps) {
  const api = useApi();
  const toast = useToast();
  const candidates = useResource('assign-candidates', async () => {
    const [users, groups] = await Promise.all([
      api.listUsers({ limit: 100 }),
      api.listGroups({ limit: 100 }),
    ]);
    return { users: users.items, groups: groups.items };
  });
  const [type, setType] = useState<'user' | 'group'>('user');
  const [target, setTarget] = useState('');
  const assign = useIdempotentAction((key, accountId: string, request: CreateAssignmentRequest) =>
    api.createAssignment(accountId, request, key),
  );
  const taken = new Set(
    account.assignments.map((item) => `${item.assignee.type}:${item.assignee.id}`),
  );
  const users: readonly User[] = (candidates.data?.users ?? []).filter(
    (user) => !taken.has(`user:${user.id}`),
  );
  const groups: readonly GroupSummary[] = (candidates.data?.groups ?? []).filter(
    (group) => !taken.has(`group:${group.id}`),
  );
  const options =
    type === 'user'
      ? users.map((user) => ({ value: user.id, label: user.display_name }))
      : groups.map((group) => ({ value: group.id, label: group.name }));
  const chosen = options.some((option) => option.value === target)
    ? target
    : (options[0]?.value ?? '');

  const submit = (): void => {
    if (chosen === '') {
      return;
    }
    void assign.run(account.id, { assignee: { type, id: chosen } }).then((result) => {
      if (result !== undefined) {
        toast.show(t('console.accounts.assigned'));
        onAssigned();
      }
    });
  };

  return (
    <Dialog
      title={t('console.accounts.assign.title', { name: account.display_name })}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={assign.busy} disabled={chosen === ''}>
            {t('console.accounts.assign.submit')}
          </Button>
        </>
      }
    >
      <fieldset className="field-block no-border">
        <legend className="label">{t('console.accounts.assign.to')}</legend>
        <Radio
          name="assign-type"
          label={t('console.accounts.assign.type.user')}
          checked={type === 'user'}
          onSelect={() => {
            setType('user');
          }}
          data-autofocus
        />
        <Radio
          name="assign-type"
          label={t('console.accounts.assign.type.group')}
          checked={type === 'group'}
          onSelect={() => {
            setType('group');
          }}
        />
      </fieldset>
      {candidates.data === null ? (
        <p role="status">{t('console.common.loading')}</p>
      ) : options.length === 0 ? (
        <p>{t('console.accounts.assign.none')}</p>
      ) : (
        <Select
          label={t('console.accounts.assign.pick')}
          value={chosen}
          onChange={(event) => {
            setTarget(event.target.value);
          }}
          options={options}
        />
      )}
      {assign.error === null ? null : (
        <ErrorBanner error={assign.error} title={t('console.accounts.assign.submit')} />
      )}
    </Dialog>
  );
}

interface AccountPanelProps {
  account: SipAccount | null;
  servers: readonly SipServerSummary[];
  onChanged: () => void;
}

type PanelDialog = 'assign' | 'delete' | null;

function AccountPanel({ account, servers, onChanged }: AccountPanelProps) {
  const api = useApi();
  const toast = useToast();
  const navigate = useNavigate();
  const creating = account === null;
  const [serverId, setServerId] = useState(account?.sip_server.id ?? servers[0]?.id ?? '');
  const [user, setUser] = useState(account?.user ?? '');
  const [authUser, setAuthUser] = useState(account?.auth_user ?? '');
  const [authEdited, setAuthEdited] = useState(!creating);
  const [displayName, setDisplayName] = useState(account?.display_name ?? '');
  const [callDisplay, setCallDisplay] = useState(account?.call_display ?? '');
  const [password, setPassword] = useState('');
  const [replacing, setReplacing] = useState(false);
  const [positions, setPositions] = useState<Record<string, string>>(() =>
    Object.fromEntries(
      (account?.assignments ?? []).map((item) => [item.id, String(item.position)]),
    ),
  );
  const [errors, setErrors] = useState<FieldError[]>([]);
  const [dialog, setDialog] = useState<PanelDialog>(null);

  const save = useIdempotentAction(async (key) => {
    const fields = {
      sip_server_id: serverId,
      user: user.trim(),
      auth_user: authUser.trim(),
      display_name: displayName.trim(),
      call_display: callDisplay.trim() === '' ? null : callDisplay.trim(),
    };
    if (account === null) {
      return api.createSipAccount({ ...fields, password }, key);
    }
    const updated = await api.updateSipAccount(
      account.id,
      replacing ? { ...fields, password } : fields,
      account.etag,
    );
    for (const item of account.assignments) {
      const next = Number(positions[item.id]);
      if (Number.isInteger(next) && next >= 1 && next !== item.position) {
        await api.updateAssignment(item.id, { position: next }, item.etag);
      }
    }
    return updated;
  });
  const unassign = useAction(done(api.deleteAssignment.bind(api)));
  const remove = useAction(done(api.deleteSipAccount.bind(api)));

  const server = servers.find((item) => item.id === serverId);

  const submit = (): void => {
    const local = validateAccountFields({
      sip_server_id: serverId,
      user: user.trim(),
      auth_user: authUser.trim(),
      display_name: displayName.trim(),
      call_display: null,
    });
    if ((creating || replacing) && password === '') {
      local.push({ field: 'password', code: 'required' });
    }
    const positionsInvalid = (account?.assignments ?? []).some((item) => {
      const value = Number(positions[item.id]);
      return !Number.isInteger(value) || value < 1;
    });
    if (positionsInvalid) {
      local.push({ field: 'position', code: 'out_of_range' });
    }
    setErrors(local);
    if (local.length > 0) {
      return;
    }
    void save.run().then((result) => {
      if (result === undefined) {
        return;
      }
      toast.show(creating ? t('console.accounts.created') : t('console.common.saved'));
      if (creating) {
        void navigate(`/accounts/${result.id}`);
      }
      onChanged();
    });
  };

  const messages = messagesFor([...errors, ...(save.error?.fieldErrors ?? [])], MESSAGES);
  const saveFailed = save.error !== null && save.error.fieldErrors.length === 0;
  const title = account === null ? t('console.accounts.new.title') : account.display_name;

  return (
    <>
      <SidePanel
        title={title}
        actions={
          account === null ? undefined : (
            <Button
              size="sm"
              variant="danger-ghost"
              icon="trash"
              onClick={() => {
                setDialog('delete');
              }}
            >
              {t('console.common.delete')}
            </Button>
          )
        }
        footer={
          <>
            <LinkButton to="/accounts">{t('console.common.cancel')}</LinkButton>
            <Button
              variant="primary"
              busy={save.busy}
              disabled={servers.length === 0}
              onClick={submit}
            >
              {creating ? t('console.accounts.create.submit') : t('console.common.save')}
            </Button>
          </>
        }
      >
        {servers.length === 0 ? <p className="hint">{t('console.accounts.no_servers')}</p> : null}
        <Select
          label={t('console.accounts.col.server')}
          value={serverId}
          error={messages.sip_server_id}
          onChange={(event) => {
            setServerId(event.target.value);
          }}
          options={servers.map((item) => ({
            value: item.id,
            label: `${item.label} · ${item.domain}`,
          }))}
        />
        <div className="field">
          <label className="label" htmlFor="ac-aor">
            {t('console.accounts.field.aor')}
          </label>
          <div className="input-group">
            <input
              id="ac-aor"
              className="input input-mono"
              value={user}
              aria-describedby="ac-aor-hint ac-aor-error"
              aria-invalid={messages.user === undefined ? undefined : 'true'}
              autoCapitalize="off"
              spellCheck={false}
              onChange={(event) => {
                setUser(event.target.value);
                if (!authEdited) {
                  setAuthUser(event.target.value);
                }
              }}
            />
            <span className="btn">@{server?.domain ?? ''}</span>
          </div>
          <p className="hint" id="ac-aor-hint">
            {t('console.accounts.field.aor.hint')}
          </p>
          <div id="ac-aor-error" aria-live="polite">
            {messages.user === undefined ? null : (
              <p className="error-text">
                <Icon name="circle-alert" size="sm" />
                <span>{messages.user}</span>
              </p>
            )}
          </div>
        </div>
        <TextField
          mono
          label={t('console.accounts.col.auth_user')}
          hint={t('console.accounts.field.auth.hint')}
          value={authUser}
          error={messages.auth_user}
          autoCapitalize="off"
          spellCheck={false}
          onChange={(event) => {
            setAuthUser(event.target.value);
            setAuthEdited(true);
          }}
        />
        <TextField
          label={t('console.accounts.field.display_name')}
          value={displayName}
          error={messages.display_name}
          onChange={(event) => {
            setDisplayName(event.target.value);
          }}
        />
        <TextField
          label={t('console.accounts.field.call_display')}
          optional
          value={callDisplay}
          onChange={(event) => {
            setCallDisplay(event.target.value);
          }}
        />
        <div className="field">
          <span className="label">{t('console.accounts.col.password')}</span>
          {creating || replacing ? (
            <div className="grid-gap-2">
              <SecretField
                label={t('console.accounts.password.new')}
                hideLabel
                value={password}
                onValueChange={setPassword}
                error={messages.password}
              />
              <p className="hint">{t('console.accounts.password.write_only')}</p>
              {replacing ? (
                <Button
                  size="sm"
                  className="justify-self-start"
                  onClick={() => {
                    setReplacing(false);
                    setPassword('');
                  }}
                >
                  {t('console.accounts.password.cancel')}
                </Button>
              ) : null}
            </div>
          ) : (
            <div className="row row-wrap">
              {account.password.set ? (
                <Badge tone="success" icon="lock">
                  {account.password.changed_at === null
                    ? t('console.accounts.password.stored')
                    : t('console.accounts.password.stored_on', {
                        when: formatDateTime(account.password.changed_at),
                      })}
                </Badge>
              ) : (
                <Badge tone="danger" icon="circle-alert">
                  {t('console.accounts.password.missing')}
                </Badge>
              )}
              <Button
                size="sm"
                onClick={() => {
                  setReplacing(true);
                }}
              >
                {account.password.set
                  ? t('console.accounts.password.replace')
                  : t('console.accounts.password.set')}
              </Button>
            </div>
          )}
        </div>
        {account === null ? null : (
          <>
            <div className="row">
              <h3 className="section-title flex-1">{t('console.accounts.assignments')}</h3>
              <Button
                size="sm"
                icon="plus"
                onClick={() => {
                  setDialog('assign');
                }}
              >
                {t('console.accounts.assign')}
              </Button>
            </div>
            {account.assignments.length > 0 ? (
              <ul className="order-list">
                {account.assignments.map((item: Assignment) => (
                  <li key={item.id}>
                    <span className="avatar avatar-sm">
                      <Icon name={item.assignee.type === 'group' ? 'users' : 'user'} size="sm" />
                    </span>
                    <div>
                      <strong>{item.assignee.name}</strong>
                      <span>
                        {item.assignee.type === 'group'
                          ? t('console.accounts.assignee.group', {
                              count: item.assignee.member_count,
                            })
                          : t('console.accounts.assignee.user')}
                      </span>
                    </div>
                    <label className="row gap-1 text-data">
                      <span>{t('console.accounts.position')}</span>
                      <input
                        className="input num w-64"
                        inputMode="numeric"
                        aria-label={t('console.accounts.position_for', {
                          name: item.assignee.name,
                        })}
                        value={positions[item.id] ?? ''}
                        onChange={(event) => {
                          setPositions((current) => ({
                            ...current,
                            [item.id]: event.target.value,
                          }));
                        }}
                      />
                    </label>
                    <IconButton
                      icon="x"
                      label={t('console.accounts.unassign', { name: item.assignee.name })}
                      onClick={() => {
                        void unassign.run(item.id, item.etag).then((result) => {
                          if (result !== undefined) {
                            toast.show(t('console.accounts.unassigned_toast'));
                            onChanged();
                          }
                        });
                      }}
                    />
                  </li>
                ))}
              </ul>
            ) : (
              <p className="muted">{t('console.accounts.unassigned')}</p>
            )}
            <p className="hint">{t('console.accounts.position.hint')}</p>
          </>
        )}
        {saveFailed ? <ErrorBanner error={save.error} title={title} /> : null}
        {unassign.error === null ? null : <ErrorBanner error={unassign.error} title={title} />}
      </SidePanel>
      {dialog === 'assign' && account !== null ? (
        <AssignDialog
          account={account}
          onClose={() => {
            setDialog(null);
          }}
          onAssigned={() => {
            setDialog(null);
            onChanged();
          }}
        />
      ) : null}
      {dialog === 'delete' && account !== null ? (
        <Dialog
          role="alertdialog"
          danger
          title={t('console.accounts.delete.title', { name: account.display_name })}
          onClose={() => {
            setDialog(null);
          }}
          footer={
            <>
              <Button
                onClick={() => {
                  setDialog(null);
                }}
                data-autofocus
              >
                {t('console.common.cancel')}
              </Button>
              <Button
                variant="danger"
                busy={remove.busy}
                onClick={() => {
                  void remove.run(account.id, account.etag).then((result) => {
                    if (result !== undefined) {
                      toast.show(t('console.accounts.deleted'));
                      setDialog(null);
                      void navigate('/accounts');
                      onChanged();
                    }
                  });
                }}
              >
                {t('console.accounts.delete.submit')}
              </Button>
            </>
          }
        >
          <p>{t('console.accounts.delete.body')}</p>
          {remove.error === null ? null : (
            <ErrorBanner error={remove.error} title={t('console.accounts.delete.submit')} />
          )}
        </Dialog>
      ) : null}
    </>
  );
}

export function AccountsPage() {
  usePageTitle(t('console.accounts.title'));
  const api = useApi();
  const { id } = useParams();
  const [search, setSearch] = useState('');
  const [serverFilter, setServerFilter] = useState('');
  const [unassignedOnly, setUnassignedOnly] = useState(false);
  const debounced = useDebounced(search);
  const servers = useResource('accounts-servers', () => api.listSipServers({ limit: 100 }));
  const accounts = useResource(
    `accounts|${debounced}|${serverFilter}|${String(unassignedOnly)}`,
    () =>
      api.listSipAccounts({
        q: debounced,
        sip_server_id: serverFilter,
        ...(unassignedOnly ? { unassigned: true } : {}),
        limit: 100,
      }),
    { keepPrevious: true },
  );
  const serverItems = servers.data?.items ?? [];
  const page = accounts.data;
  const items = page?.items ?? [];
  const creating = id === 'new';
  const selected = creating ? null : (items.find((item) => item.id === id) ?? items[0] ?? null);
  const filtersActive = debounced !== '' || serverFilter !== '' || unassignedOnly;

  const columns: Column<SipAccount>[] = [
    {
      id: 'account',
      header: t('console.accounts.col.account'),
      primary: true,
      sorted: 'ascending',
      cell: (account) => (
        <div className="cell-main">
          <Link
            to={`/accounts/${account.id}`}
            aria-current={selected?.id === account.id ? 'true' : undefined}
          >
            {account.display_name}
          </Link>
          <span className="mono muted">{account.aor}</span>
        </div>
      ),
    },
    {
      id: 'server',
      header: t('console.accounts.col.server'),
      cell: (account) => account.sip_server.label,
    },
    {
      id: 'assigned',
      header: t('console.accounts.col.assigned'),
      cell: (account) => (
        <div className="row row-wrap gap-1">
          {account.assignments.length === 0 ? (
            <Badge tone="warning">{t('console.accounts.unassigned')}</Badge>
          ) : (
            account.assignments.map((item) => (
              <Chip key={item.id} icon={item.assignee.type === 'group' ? 'users' : 'user'}>
                {item.assignee.name}
              </Chip>
            ))
          )}
        </div>
      ),
    },
    {
      id: 'password',
      header: t('console.accounts.col.password'),
      cell: (account) =>
        account.password.set ? (
          <Badge tone="success" icon="lock">
            {t('console.accounts.password.stored')}
          </Badge>
        ) : (
          <Badge tone="danger" icon="circle-alert">
            {t('console.accounts.password.missing')}
          </Badge>
        ),
    },
  ];

  const addButton = (
    <LinkButton variant="primary" icon="plus" to="/accounts/new">
      {t('console.accounts.add')}
    </LinkButton>
  );

  const isEmpty = page !== null && page.total === 0 && !filtersActive && !creating;

  return (
    <>
      <PageHead
        title={t('console.accounts.title')}
        description={t('console.accounts.description')}
        actions={addButton}
      />
      {accounts.status === 'error' && page === null ? (
        <ErrorState
          title={t('console.accounts.error.title')}
          error={accounts.error}
          onRetry={accounts.reload}
        />
      ) : isEmpty ? (
        <EmptyState
          icon="contact"
          title={t('console.accounts.empty.title')}
          body={t('console.accounts.empty.body')}
          actions={
            <>
              {addButton}
              <LinkButton to="/sip-servers">{t('console.accounts.empty.servers')}</LinkButton>
            </>
          }
        />
      ) : (
        <>
          <div className="toolbar" role="search">
            <SearchField
              label={t('console.accounts.search')}
              value={search}
              onValueChange={setSearch}
            />
            <Select
              label={t('console.accounts.col.server')}
              hideLabel
              value={serverFilter}
              onChange={(event) => {
                setServerFilter(event.target.value);
              }}
              options={[
                { value: '', label: t('console.accounts.filter.any_server') },
                ...serverItems.map((server) => ({ value: server.id, label: server.label })),
              ]}
            />
            <Checkbox
              label={t('console.accounts.filter.unassigned')}
              checked={unassignedOnly}
              onCheckedChange={setUnassignedOnly}
            />
            <span className="toolbar-count" role="status">
              {page === null
                ? ''
                : t('console.accounts.count', { count: page.total ?? items.length })}
            </span>
          </div>
          {page === null ? (
            <TableSkeleton label={t('console.accounts.loading')} columns={4} />
          ) : (
            <div className="split">
              {items.length === 0 ? (
                <EmptyState
                  icon="search"
                  title={t('console.common.noresults.title')}
                  body={t('console.common.noresults.body')}
                  actions={
                    <Button
                      onClick={() => {
                        setSearch('');
                        setServerFilter('');
                        setUnassignedOnly(false);
                      }}
                    >
                      {t('console.common.clear_filters')}
                    </Button>
                  }
                />
              ) : (
                <DataTable
                  label={t('console.accounts.title')}
                  rows={items}
                  rowKey={(account) => account.id}
                  columns={columns}
                  selectedKey={selected?.id ?? null}
                  busy={accounts.refreshing}
                />
              )}
              {creating || selected !== null ? (
                <AccountPanel
                  key={
                    selected === null
                      ? 'new'
                      : `${selected.etag}|${selected.assignments.map((item) => item.id + item.etag).join(',')}`
                  }
                  account={selected}
                  servers={serverItems}
                  onChanged={accounts.reload}
                />
              ) : null}
            </div>
          )}
        </>
      )}
    </>
  );
}

import { useRef, useState } from 'react';
import { Link } from 'react-router';
import type {
  CreateUserRequest,
  CreateUserResponse,
  FieldError,
  GroupSummary,
  User,
  UserListQuery,
} from '../api/contract';
import { useApi } from '../app/ApiProvider';
import {
  Avatar,
  Chip,
  EmptyState,
  ErrorState,
  PageHead,
  TableSkeleton,
} from '../components/Display';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import { Radio } from '../components/Controls';
import { ErrorBanner } from '../components/ErrorBanner';
import { messagesFor } from '../components/fieldErrors';
import type { FieldMessages } from '../components/fieldErrors';
import { MenuButton } from '../components/MenuButton';
import { Icon } from '../components/Icon';
import { Pagination } from '../components/Pagination';
import { SearchField } from '../components/SearchField';
import { SecretField, readSecret } from '../components/SecretField';
import { Select } from '../components/Select';
import { DataTable } from '../components/Table';
import type { Column } from '../components/Table';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import {
  DisableUserDialog,
  OneTimePasswordDialog,
  ResetPasswordDialog,
} from '../components/UserDialogs';
import { UserStatusBadge } from '../components/UserStatusBadge';
import { formatDateTime } from '../format';
import { useAction, useIdempotentAction } from '../hooks/useAction';
import { useAvatarSrc } from '../hooks/useAvatarSrc';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { parseChoice, useUrlFilters, useUrlText } from '../hooks/useUrlState';
import { t } from '../i18n';
import { usePasswordMinLength } from '../hooks/usePasswordMinLength';
import { validateEmail, validateNewPassword, validateRequired } from '../validation/rules';

const PAGE_SIZE = 10;

const USER_STATUSES: readonly NonNullable<UserListQuery['status']>[] = [
  'active',
  'disabled',
  'locked',
];

const CREATE_MESSAGES: FieldMessages = {
  email: 'console.users.field.email.invalid',
  'email:taken': 'console.users.field.email.taken',
  display_name: 'console.users.field.display_name.required',
  password: 'console.users.field.password.length',
};

interface CreateUserDialogProps {
  groups: readonly GroupSummary[];
  onClose: () => void;
  onCreated: (response: CreateUserResponse) => void;
}

function CreateUserDialog({ groups, onClose, onCreated }: CreateUserDialogProps) {
  const api = useApi();
  const [displayName, setDisplayName] = useState('');
  const [email, setEmail] = useState('');
  const [mode, setMode] = useState<'generate' | 'set'>('generate');
  const passwordRef = useRef<HTMLInputElement>(null);
  const [groupId, setGroupId] = useState('');
  const [extension, setExtension] = useState('');
  const [errors, setErrors] = useState<FieldError[]>([]);
  const minLength = usePasswordMinLength();
  const create = useIdempotentAction((key, request: CreateUserRequest) =>
    api.createUser(request, key),
  );

  const submit = (): void => {
    const password = readSecret(passwordRef.current);
    const local = [
      validateRequired(displayName, 'display_name'),
      validateEmail(email),
      mode === 'set' ? validateNewPassword(password, minLength) : null,
    ].filter((error): error is FieldError => error !== null);
    setErrors(local);
    if (local.length > 0) {
      return;
    }
    const trimmedExtension = extension.trim();
    void create
      .run({
        email: email.trim(),
        display_name: displayName.trim(),
        ...(trimmedExtension === '' ? {} : { attributes: { extension: trimmedExtension } }),
        group_ids: groupId === '' ? [] : [groupId],
        password: mode === 'generate' ? { mode: 'generate' } : { mode: 'set', value: password },
      })
      .then((result) => {
        if (result !== undefined) {
          onCreated(result);
        }
      });
  };

  const messages = messagesFor([...errors, ...(create.error?.fieldErrors ?? [])], CREATE_MESSAGES, {
    n: minLength,
  });
  return (
    <Dialog
      title={t('console.users.create.title')}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={create.busy}>
            {t('console.users.create.submit')}
          </Button>
        </>
      }
    >
      <TextField
        label={t('console.users.field.display_name')}
        value={displayName}
        onChange={(event) => {
          setDisplayName(event.target.value);
        }}
        error={messages.display_name}
        data-autofocus
      />
      <TextField
        label={t('console.users.field.email')}
        type="email"
        value={email}
        onChange={(event) => {
          setEmail(event.target.value);
        }}
        error={messages.email}
        autoComplete="off"
      />
      <fieldset className="field-block no-border">
        <legend className="label">{t('console.users.field.first_password')}</legend>
        <Radio
          name="first-password"
          label={t('console.users.field.password.generate')}
          checked={mode === 'generate'}
          onSelect={() => {
            setMode('generate');
          }}
        />
        <Radio
          name="first-password"
          label={t('console.users.field.password.set')}
          checked={mode === 'set'}
          onSelect={() => {
            setMode('set');
          }}
        />
        {mode === 'set' ? (
          <SecretField
            ref={passwordRef}
            label={t('console.users.field.password.input')}
            hint={t('console.users.field.password.min', { n: minLength })}
            error={messages.password}
          />
        ) : null}
        <p className="hint">{t('console.users.field.password.hint')}</p>
      </fieldset>
      <Select
        label={t('console.users.field.groups')}
        optional
        hint={t('console.users.field.groups.hint')}
        value={groupId}
        onChange={(event) => {
          setGroupId(event.target.value);
        }}
        options={[
          { value: '', label: t('console.common.select_none') },
          ...groups.map((group) => ({ value: group.id, label: group.name })),
        ]}
      />
      <TextField
        label={t('console.users.field.extension')}
        optional
        className="num"
        value={extension}
        onChange={(event) => {
          setExtension(event.target.value);
        }}
      />
      {create.error !== null && create.error.fieldErrors.length === 0 ? (
        <ErrorBanner error={create.error} title={t('console.users.create.title')} />
      ) : null}
    </Dialog>
  );
}

interface OneTime {
  name: string;
  password: string;
}

export function UsersPage() {
  usePageTitle(t('console.users.title'));
  const api = useApi();
  const toast = useToast();
  const filters = useUrlFilters();
  const [search, setSearch] = useUrlText('q');
  const query = filters.value('q');
  const status = parseChoice(filters.value('status'), USER_STATUSES);
  const groupId = filters.value('group');
  const [creating, setCreating] = useState(filters.value('add') === '1');
  const [disabling, setDisabling] = useState<User | null>(null);
  const [resetting, setResetting] = useState<User | null>(null);
  const [oneTime, setOneTime] = useState<OneTime | null>(null);
  const pager = filters.pager;

  const groups = useResource('groups-filter', () => api.listGroups({ limit: 100 }));
  const enable = useAction(api.enableUser.bind(api));
  const avatarSrc = useAvatarSrc();
  const users = useResource(
    `users|${query}|${status ?? ''}|${groupId}|${pager.cursor ?? ''}`,
    () =>
      api.listUsers({
        q: query,
        ...(status === undefined ? {} : { status }),
        group_id: groupId,
        limit: PAGE_SIZE,
        ...(pager.cursor === undefined ? {} : { cursor: pager.cursor }),
      }),
    { keepPrevious: true },
  );

  const page = users.data;
  const filtersActive = query !== '' || status !== undefined || groupId !== '';
  const groupItems = groups.data?.items ?? [];

  const closeCreate = (): void => {
    setCreating(false);
    if (filters.value('add') !== '') {
      filters.set({ add: '' });
    }
  };

  const clearFilters = (): void => {
    filters.set({ q: '', status: '', group: '' });
  };

  const columns: Column<User>[] = [
    {
      id: 'user',
      header: t('console.users.col.user'),
      primary: true,
      sorted: 'ascending',
      cell: (user) => (
        <div className="row">
          <Avatar name={user.display_name} src={avatarSrc(user.id, user.avatar)} />
          <div className="cell-main">
            <Link to={`/users/${user.id}`}>{user.display_name}</Link>
            <span className="muted">{user.email}</span>
          </div>
        </div>
      ),
    },
    {
      id: 'groups',
      header: t('console.users.col.groups'),
      cell: (user) => (
        <div className="row row-wrap gap-1">
          {user.groups.length === 0 ? (
            <span className="muted">{t('console.common.none')}</span>
          ) : (
            user.groups.map((group) => <Chip key={group.id}>{group.name}</Chip>)
          )}
        </div>
      ),
    },
    {
      id: 'accounts',
      header: t('console.users.col.accounts'),
      numeric: true,
      cell: (user) => user.account_count,
    },
    {
      id: 'devices',
      header: t('console.users.col.devices'),
      numeric: true,
      cell: (user) => user.device_count,
    },
    {
      id: 'status',
      header: t('console.users.col.status'),
      cell: (user) => <UserStatusBadge user={user} />,
    },
    {
      id: 'last',
      header: t('console.users.col.last_sign_in'),
      numeric: true,
      cell: (user) =>
        user.last_sign_in === null ? (
          <span className="muted">{t('console.users.never')}</span>
        ) : (
          formatDateTime(user.last_sign_in)
        ),
    },
    {
      id: 'actions',
      header: t('console.common.actions'),
      actions: true,
      cell: (user) => (
        <MenuButton
          label={t('console.users.row_actions', { name: user.display_name })}
          wrapperClassName="row-actions"
          triggerClassName="btn btn-ghost btn-icon btn-sm"
          trigger={<Icon name="dots" size="sm" />}
          items={[
            { id: 'open', label: t('console.common.open'), icon: 'user', to: `/users/${user.id}` },
            {
              id: 'reset',
              label: t('console.user.reset_password'),
              icon: 'key',
              onSelect: () => {
                setResetting(user);
              },
            },
            user.status === 'disabled'
              ? {
                  id: 'enable',
                  label: t('console.user.enable'),
                  icon: 'check',
                  onSelect: () => {
                    void enable.run(user.id).then((result) => {
                      if (result !== undefined) {
                        toast.show(t('console.users.enabled'));
                        users.reload();
                      }
                    });
                  },
                }
              : {
                  id: 'disable',
                  label: t('console.user.disable'),
                  icon: 'x',
                  danger: true,
                  onSelect: () => {
                    setDisabling(user);
                  },
                },
          ]}
        />
      ),
    },
  ];

  const total = page?.total ?? 0;
  const from = pager.index * PAGE_SIZE + 1;
  const to = from + (page?.items.length ?? 0) - 1;
  const isEmpty = page !== null && total === 0 && !filtersActive;

  return (
    <>
      <PageHead
        title={t('console.users.title')}
        description={t('console.users.description')}
        actions={
          <Button
            variant="primary"
            icon="user-plus"
            onClick={() => {
              setCreating(true);
            }}
          >
            {t('console.users.add')}
          </Button>
        }
      />
      {users.status === 'error' && page === null ? (
        <ErrorState
          title={t('console.users.error.title')}
          error={users.error}
          onRetry={users.reload}
        />
      ) : isEmpty ? (
        <EmptyState
          icon="users"
          title={t('console.users.empty.title')}
          body={t('console.users.empty.body')}
          actions={
            <Button
              variant="primary"
              icon="user-plus"
              onClick={() => {
                setCreating(true);
              }}
            >
              {t('console.users.add')}
            </Button>
          }
        />
      ) : (
        <>
          <div className="toolbar" role="search">
            <SearchField
              label={t('console.users.search')}
              value={search}
              onValueChange={setSearch}
            />
            <Select
              label={t('console.users.filter.status')}
              hideLabel
              value={status ?? ''}
              onChange={(event) => {
                filters.set({ status: parseChoice(event.target.value, USER_STATUSES) ?? '' });
              }}
              options={[
                { value: '', label: t('console.users.filter.any_status') },
                { value: 'active', label: t('console.status.active') },
                { value: 'disabled', label: t('console.status.disabled') },
                { value: 'locked', label: t('console.status.locked') },
              ]}
            />
            <Select
              label={t('console.users.filter.group')}
              hideLabel
              value={groupId}
              onChange={(event) => {
                filters.set({ group: event.target.value });
              }}
              options={[
                { value: '', label: t('console.users.filter.any_group') },
                ...groupItems.map((group) => ({ value: group.id, label: group.name })),
              ]}
            />
            <span className="toolbar-count" role="status">
              {page === null ? '' : t('console.users.count', { count: total })}
            </span>
          </div>
          {page === null ? (
            <TableSkeleton label={t('console.users.loading')} columns={6} />
          ) : page.items.length === 0 ? (
            <EmptyState
              icon="search"
              title={t('console.users.noresults.title')}
              body={t('console.users.noresults.body')}
              actions={<Button onClick={clearFilters}>{t('console.common.clear_filters')}</Button>}
            />
          ) : (
            <>
              <DataTable
                label={t('console.users.title')}
                rows={page.items}
                rowKey={(user) => user.id}
                columns={columns}
                rowClassName={(user) => (user.status === 'disabled' ? 'row-muted' : undefined)}
                busy={users.refreshing}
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
      {creating ? (
        <CreateUserDialog
          groups={groupItems}
          onClose={closeCreate}
          onCreated={(response) => {
            closeCreate();
            const password = response.one_time_password;
            if (response.password_unavailable) {
              toast.show(t('console.users.created_password_unavailable'));
              setResetting(response.user);
            } else {
              toast.show(
                password === null
                  ? t('console.users.created')
                  : t('console.users.created_with_password'),
              );
            }
            if (password !== null) {
              setOneTime({ name: response.user.display_name, password });
            }
            users.reload();
          }}
        />
      ) : null}
      {disabling === null ? null : (
        <DisableUserDialog
          user={disabling}
          onClose={() => {
            setDisabling(null);
          }}
          onDone={() => {
            setDisabling(null);
            users.reload();
          }}
        />
      )}
      {resetting === null ? null : (
        <ResetPasswordDialog
          user={resetting}
          onClose={() => {
            setResetting(null);
          }}
          onDone={(result) => {
            const name = resetting.display_name;
            setResetting(null);
            if (result.one_time_password !== null) {
              setOneTime({ name, password: result.one_time_password });
            }
            users.reload();
          }}
        />
      )}
      {oneTime === null ? null : (
        <OneTimePasswordDialog
          name={oneTime.name}
          password={oneTime.password}
          onClose={() => {
            setOneTime(null);
          }}
        />
      )}
    </>
  );
}

import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import type { CreateGroupRequest, FieldError, Group, GroupSummary, UserRef } from '../api/contract';
import type { ApiError } from '../api/errors';
import { useApi } from '../app/ApiProvider';
import { Button, IconButton, LinkButton } from '../components/Button';
import { Checkbox } from '../components/Controls';
import { Dialog } from '../components/Dialog';
import {
  Avatar,
  CardSkeleton,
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
import { DataTable } from '../components/Table';
import type { Column } from '../components/Table';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import { done, useAction, useIdempotentAction } from '../hooks/useAction';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import { validateRequired } from '../validation/rules';

const NAME_MESSAGES: FieldMessages = {
  name: 'console.groups.field.name.required',
  'name:taken': 'console.groups.field.name.taken',
};

interface NameDialogProps {
  title: string;
  submitLabel: string;
  initial: string;
  onClose: () => void;
  onSubmit: (name: string) => Promise<unknown>;
  error: FieldError[];
  busy: boolean;
  failure: ApiError | null;
  onReload?: (() => void) | undefined;
}

function NameDialog({
  title,
  submitLabel,
  initial,
  onClose,
  onSubmit,
  error,
  busy,
  failure,
  onReload,
}: NameDialogProps) {
  const [name, setName] = useState(initial);
  const [local, setLocal] = useState<FieldError[]>([]);
  const submit = (): void => {
    const problem = validateRequired(name, 'name');
    setLocal(problem === null ? [] : [problem]);
    if (problem === null) {
      void onSubmit(name.trim());
    }
  };
  const messages = messagesFor([...local, ...error], NAME_MESSAGES);
  return (
    <Dialog
      title={title}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>
            {submitLabel}
          </Button>
        </>
      }
    >
      <TextField
        label={t('console.groups.field.name')}
        hint={t('console.groups.field.name.hint')}
        value={name}
        onChange={(event) => {
          setName(event.target.value);
        }}
        error={messages.name}
        data-autofocus
      />
      {failure !== null && error.length === 0 ? (
        <ErrorBanner error={failure} title={title} onReload={onReload} />
      ) : null}
    </Dialog>
  );
}

interface AddMembersDialogProps {
  group: Group;
  onClose: () => void;
  onAdded: () => void;
}

function AddMembersDialog({ group, onClose, onAdded }: AddMembersDialogProps) {
  const api = useApi();
  const toast = useToast();
  const candidates = useResource(`candidates|${group.id}`, async () => {
    const [users, members] = await Promise.all([
      api.listUsers({ limit: 100 }),
      api.listGroupMembers(group.id, { limit: 100 }),
    ]);
    const memberIds = new Set(members.items.map((member) => member.id));
    return users.items.filter((user) => !memberIds.has(user.id));
  });
  const [selected, setSelected] = useState<string[]>([]);
  const add = useAction(async (ids: string[]) => {
    for (const id of ids) {
      await api.addGroupMember(group.id, id);
    }
    return true;
  });
  const submit = (): void => {
    if (selected.length === 0) {
      return;
    }
    void add.run(selected).then((result) => {
      if (result !== undefined) {
        toast.show(t('console.groups.member_added'));
        onAdded();
      }
    });
  };
  return (
    <Dialog
      title={t('console.groups.add_members.title', { name: group.name })}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={add.busy} disabled={selected.length === 0}>
            {t('console.groups.add_members.submit')}
          </Button>
        </>
      }
    >
      {candidates.data === null ? (
        candidates.status === 'error' ? (
          <ErrorBanner error={candidates.error} title={t('console.groups.add_members')} />
        ) : (
          <p role="status">{t('console.common.loading')}</p>
        )
      ) : candidates.data.length === 0 ? (
        <p>{t('console.groups.add_members.none')}</p>
      ) : (
        <div className="grid-gap-2">
          {candidates.data.map((user, index) => (
            <Checkbox
              key={user.id}
              label={`${user.display_name} · ${user.email}`}
              checked={selected.includes(user.id)}
              data-autofocus={index === 0 ? true : undefined}
              onCheckedChange={(checked) => {
                setSelected((current) =>
                  checked ? [...current, user.id] : current.filter((id) => id !== user.id),
                );
              }}
            />
          ))}
        </div>
      )}
      {add.error === null ? null : (
        <ErrorBanner error={add.error} title={t('console.groups.add_members')} />
      )}
    </Dialog>
  );
}

interface GroupPanelProps {
  summary: GroupSummary;
  onChanged: () => void;
  onDeleted: () => void;
}

type PanelDialog = 'rename' | 'delete' | 'members' | null;

function GroupPanel({ summary, onChanged, onDeleted }: GroupPanelProps) {
  const api = useApi();
  const toast = useToast();
  const [dialog, setDialog] = useState<PanelDialog>(null);
  const group = useResource(
    `group|${summary.id}|${summary.etag}|${String(summary.line_count)}`,
    () => api.getGroup(summary.id),
  );
  const members = useResource(`members|${summary.id}|${summary.member_count}`, () =>
    api.listGroupMembers(summary.id, { limit: 4 }),
  );
  const rename = useAction(api.updateGroup.bind(api));
  const remove = useAction(done(api.deleteGroup.bind(api)));
  const removeMember = useAction(done(api.removeGroupMember.bind(api)));
  const detail = group.data;

  if (detail === null) {
    return group.status === 'error' ? (
      <ErrorState
        title={t('console.groups.error.title')}
        error={group.error}
        onRetry={group.reload}
      />
    ) : (
      <CardSkeleton label={t('console.groups.loading')} />
    );
  }

  const memberRows: readonly UserRef[] = members.data?.items ?? [];
  const closeDialog = (): void => {
    setDialog(null);
    rename.clear();
    remove.clear();
  };

  return (
    <>
      <SidePanel
        title={detail.name}
        actions={
          <>
            <Button
              size="sm"
              icon="pencil"
              onClick={() => {
                setDialog('rename');
              }}
            >
              {t('console.common.rename')}
            </Button>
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
          </>
        }
      >
        <div className="row">
          <h3 className="section-title flex-1">
            {t('console.groups.members_count', { count: summary.member_count })}
          </h3>
          <Button
            size="sm"
            icon="user-plus"
            onClick={() => {
              setDialog('members');
            }}
          >
            {t('console.groups.add_members')}
          </Button>
        </div>
        {memberRows.length === 0 ? (
          <p className="muted">{t('console.groups.members_empty')}</p>
        ) : (
          <ul className="list card">
            {memberRows.map((member) => (
              <li className="list-row" key={member.id}>
                <Avatar name={member.display_name} />
                <span className="flex-1 text-body">{member.display_name}</span>
                <IconButton
                  icon="x"
                  label={t('console.groups.remove_member', { name: member.display_name })}
                  onClick={() => {
                    void removeMember.run(detail.id, member.id).then((result) => {
                      if (result !== undefined) {
                        toast.show(t('console.groups.member_removed'));
                        onChanged();
                      }
                    });
                  }}
                />
              </li>
            ))}
          </ul>
        )}
        {summary.member_count > memberRows.length ? (
          <Link to={`/users?group=${detail.id}`}>
            {t('console.groups.show_all_members', { count: summary.member_count })}
          </Link>
        ) : null}
        <div className="row">
          <h3 className="section-title flex-1">{t('console.groups.col.lines')}</h3>
          <LinkButton size="sm" icon="plus" to="/accounts">
            {t('console.user.assign_account')}
          </LinkButton>
        </div>
        {detail.lines.length === 0 ? (
          <p className="muted">{t('console.groups.lines_empty')}</p>
        ) : (
          <ul className="list card">
            {detail.lines.map((line) => (
              <li className="list-row" key={line.id}>
                <span className="avatar avatar-square">
                  <Icon name="contact" />
                </span>
                <div className="grid-gap-1">
                  <strong className="text-body">{line.label}</strong>
                  <span className="mono muted">{line.aor}</span>
                </div>
              </li>
            ))}
          </ul>
        )}
        <p className="hint">
          {t('console.groups.overrides_hint', { count: summary.override_count })}{' '}
          <Link to={`/policies?layer=group&group=${detail.id}`}>
            {t('console.groups.edit_policies')}
          </Link>
        </p>
        {removeMember.error === null ? null : (
          <ErrorBanner error={removeMember.error} title={detail.name} />
        )}
      </SidePanel>
      {dialog === 'rename' ? (
        <NameDialog
          title={t('console.groups.rename.title')}
          submitLabel={t('console.groups.rename.submit')}
          initial={detail.name}
          onClose={closeDialog}
          error={rename.error?.fieldErrors ?? []}
          busy={rename.busy}
          failure={rename.error}
          onReload={() => {
            closeDialog();
            onChanged();
          }}
          onSubmit={async (name) => {
            const result = await rename.run(detail.id, { name }, detail.etag);
            if (result !== undefined) {
              toast.show(t('console.groups.renamed'));
              closeDialog();
              onChanged();
            }
          }}
        />
      ) : null}
      {dialog === 'delete' ? (
        <Dialog
          role="alertdialog"
          danger
          title={t('console.groups.delete.title', { name: detail.name })}
          onClose={closeDialog}
          footer={
            <>
              <Button onClick={closeDialog} data-autofocus>
                {t('console.common.cancel')}
              </Button>
              <Button
                variant="danger"
                busy={remove.busy}
                onClick={() => {
                  void remove.run(detail.id, detail.etag).then((result) => {
                    if (result !== undefined) {
                      toast.show(t('console.groups.deleted'));
                      closeDialog();
                      onDeleted();
                    }
                  });
                }}
              >
                {t('console.groups.delete.submit')}
              </Button>
            </>
          }
        >
          <p>
            {t('console.groups.delete.body', {
              members: summary.member_count,
              lines: summary.line_count,
              overrides: summary.override_count,
            })}
          </p>
          {remove.error === null ? null : (
            <ErrorBanner
              error={remove.error}
              title={t('console.groups.delete.submit')}
              onReload={() => {
                closeDialog();
                onChanged();
              }}
            />
          )}
        </Dialog>
      ) : null}
      {dialog === 'members' ? (
        <AddMembersDialog
          group={detail}
          onClose={closeDialog}
          onAdded={() => {
            closeDialog();
            onChanged();
          }}
        />
      ) : null}
    </>
  );
}

export function GroupsPage() {
  usePageTitle(t('console.groups.title'));
  const api = useApi();
  const navigate = useNavigate();
  const toast = useToast();
  const { id } = useParams();
  const [creating, setCreating] = useState(false);
  const groups = useResource('groups', () => api.listGroups({ limit: 100 }));
  const create = useIdempotentAction((key, request: CreateGroupRequest) =>
    api.createGroup(request, key),
  );
  const items = groups.data?.items ?? [];
  const selected = items.find((group) => group.id === id) ?? items[0];

  const columns: Column<GroupSummary>[] = [
    {
      id: 'name',
      header: t('console.groups.col.name'),
      primary: true,
      sorted: 'ascending',
      cell: (group) => (
        <div className="cell-main">
          <Link
            to={`/groups/${group.id}`}
            aria-current={selected?.id === group.id ? 'true' : undefined}
          >
            {group.name}
          </Link>
        </div>
      ),
    },
    {
      id: 'members',
      header: t('console.groups.col.members'),
      numeric: true,
      cell: (group) => group.member_count,
    },
    {
      id: 'lines',
      header: t('console.groups.col.lines'),
      numeric: true,
      cell: (group) => group.line_count,
    },
    {
      id: 'overrides',
      header: t('console.groups.col.overrides'),
      numeric: true,
      cell: (group) => group.override_count,
    },
  ];

  const addButton = (
    <Button
      variant="primary"
      icon="plus"
      onClick={() => {
        setCreating(true);
      }}
    >
      {t('console.groups.add')}
    </Button>
  );

  return (
    <>
      <PageHead
        title={t('console.groups.title')}
        description={t('console.groups.description')}
        actions={addButton}
      />
      {groups.data === null ? (
        groups.status === 'error' ? (
          <ErrorState
            title={t('console.groups.error.title')}
            error={groups.error}
            onRetry={groups.reload}
          />
        ) : (
          <TableSkeleton label={t('console.groups.loading')} columns={4} />
        )
      ) : items.length === 0 ? (
        <EmptyState
          icon="users"
          title={t('console.groups.empty.title')}
          body={t('console.groups.empty.body')}
          actions={addButton}
        />
      ) : (
        <div className="split">
          <DataTable
            label={t('console.groups.title')}
            rows={items}
            rowKey={(group) => group.id}
            columns={columns}
            selectedKey={selected?.id ?? null}
          />
          {selected === undefined ? null : (
            <GroupPanel
              key={selected.id}
              summary={selected}
              onChanged={groups.reload}
              onDeleted={() => {
                void navigate('/groups');
                groups.reload();
              }}
            />
          )}
        </div>
      )}
      {creating ? (
        <NameDialog
          title={t('console.groups.create.title')}
          submitLabel={t('console.groups.create.submit')}
          initial=""
          onClose={() => {
            setCreating(false);
            create.clear();
          }}
          error={create.error?.fieldErrors ?? []}
          busy={create.busy}
          failure={create.error}
          onSubmit={async (name) => {
            const result = await create.run({ name });
            if (result !== undefined) {
              setCreating(false);
              toast.show(t('console.groups.created'));
              void navigate(`/groups/${result.id}`);
              groups.reload();
            }
          }}
        />
      ) : null}
    </>
  );
}

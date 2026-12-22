import { useState } from 'react';
import { Link, useParams } from 'react-router';
import type { Device, FieldError, GroupSummary, UserDetail } from '../api/contract';
import { isApiError } from '../api/errors';
import { useApi } from '../app/ApiProvider';
import { auditActionLabel } from '../audit';
import { Button, IconButton, LinkButton } from '../components/Button';
import { Switch } from '../components/Controls';
import {
  Avatar,
  Badge,
  Banner,
  CardSkeleton,
  Chip,
  EmptyState,
  ErrorState,
} from '../components/Display';
import { Dialog } from '../components/Dialog';
import { ErrorBanner } from '../components/ErrorBanner';
import { messagesFor } from '../components/fieldErrors';
import type { FieldMessages } from '../components/fieldErrors';
import { Icon } from '../components/Icon';
import { Breadcrumb, Card } from '../components/Panels';
import { AvatarControl } from '../components/AvatarControl';
import { Select } from '../components/Select';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import {
  DisableUserDialog,
  OneTimePasswordDialog,
  ResetPasswordDialog,
  RevokeDeviceDialog,
  deviceName,
} from '../components/UserDialogs';
import { platformLabel } from '../labels';
import { UserStatusBadge } from '../components/UserStatusBadge';
import { formatDateTime } from '../format';
import { done, useAction } from '../hooks/useAction';
import { useAvatarSrc } from '../hooks/useAvatarSrc';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import { validateEmail, validateRequired } from '../validation/rules';

const PROFILE_MESSAGES: FieldMessages = {
  email: 'console.users.field.email.invalid',
  'email:taken': 'console.users.field.email.taken',
  display_name: 'console.users.field.display_name.required',
};

interface EditProfileDialogProps {
  user: UserDetail;
  onClose: () => void;
  onSaved: () => void;
}

function EditProfileDialog({ user, onClose, onSaved }: EditProfileDialogProps) {
  const api = useApi();
  const toast = useToast();
  const [displayName, setDisplayName] = useState(user.display_name);
  const [email, setEmail] = useState(user.email);
  const [extension, setExtension] = useState(user.attributes.extension ?? '');
  const [errors, setErrors] = useState<FieldError[]>([]);
  const save = useAction(api.updateUser.bind(api));

  const submit = (): void => {
    const local = [validateRequired(displayName, 'display_name'), validateEmail(email)].filter(
      (error): error is FieldError => error !== null,
    );
    setErrors(local);
    if (local.length > 0) {
      return;
    }
    const trimmed = extension.trim();
    void save
      .run(
        user.id,
        {
          display_name: displayName.trim(),
          email: email.trim(),
          attributes: trimmed === '' ? {} : { extension: trimmed },
        },
        user.etag,
      )
      .then((result) => {
        if (result !== undefined) {
          toast.show(t('console.users.profile_saved'));
          onSaved();
        }
      });
  };

  const messages = messagesFor([...errors, ...(save.error?.fieldErrors ?? [])], PROFILE_MESSAGES);
  return (
    <Dialog
      title={t('console.users.edit.title')}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={save.busy}>
            {t('console.common.save')}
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
      {save.error !== null && save.error.fieldErrors.length === 0 ? (
        <ErrorBanner error={save.error} title={t('console.users.edit.title')} onReload={onSaved} />
      ) : null}
    </Dialog>
  );
}

interface AddToGroupDialogProps {
  user: UserDetail;
  groups: readonly GroupSummary[];
  onClose: () => void;
  onAdded: () => void;
}

function AddToGroupDialog({ user, groups, onClose, onAdded }: AddToGroupDialogProps) {
  const api = useApi();
  const toast = useToast();
  const memberOf = new Set(user.groups.map((group) => group.id));
  const available = groups.filter((group) => !memberOf.has(group.id));
  const [groupId, setGroupId] = useState(available[0]?.id ?? '');
  const add = useAction(done(api.addGroupMember.bind(api)));
  const submit = (): void => {
    if (groupId === '') {
      return;
    }
    void add.run(groupId, user.id).then((result) => {
      if (result !== undefined) {
        toast.show(t('console.groups.member_added'));
        onAdded();
      }
    });
  };
  return (
    <Dialog
      title={t('console.user.add_to_group.title', { name: user.display_name })}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={add.busy} disabled={available.length === 0}>
            {t('console.user.add_to_group.submit')}
          </Button>
        </>
      }
    >
      {available.length === 0 ? (
        <p>{t('console.user.add_to_group.none')}</p>
      ) : (
        <Select
          label={t('console.users.field.groups')}
          value={groupId}
          onChange={(event) => {
            setGroupId(event.target.value);
          }}
          options={available.map((group) => ({ value: group.id, label: group.name }))}
          data-autofocus
        />
      )}
      {add.error === null ? null : (
        <ErrorBanner error={add.error} title={t('console.user.add_to_group.submit')} />
      )}
    </Dialog>
  );
}

type Dialogs = 'edit' | 'disable' | 'reset' | 'group' | null;

interface RevealedPassword {
  name: string;
  password: string;
}

interface UserContentProps {
  user: UserDetail;
  reload: () => void;
}

interface PictureOverride {
  base: string | undefined;
  value: string | undefined;
}

function UserContent({ user, reload }: UserContentProps) {
  const api = useApi();
  const toast = useToast();
  const [dialog, setDialog] = useState<Dialogs>(null);
  const [revoking, setRevoking] = useState<Device | null>(null);
  const [revealed, setRevealed] = useState<RevealedPassword | null>(null);
  const [override, setOverride] = useState<PictureOverride | null>(null);
  const picture = override !== null && override.base === user.avatar ? override.value : user.avatar;
  const avatarSrc = useAvatarSrc();
  const groups = useResource('groups-all', () => api.listGroups({ limit: 100 }));
  const enable = useAction(api.enableUser.bind(api));
  const reorder = useAction(api.setUserAccountOrder.bind(api));
  const update = useAction(api.updateUser.bind(api));
  const removeMember = useAction(done(api.removeGroupMember.bind(api)));
  const disabled = user.status === 'disabled';

  const move = (index: number, step: -1 | 1): void => {
    const ids = user.accounts.map((entry) => entry.assignment_id);
    const target = index + step;
    const current = ids[index];
    const other = ids[target];
    if (current === undefined || other === undefined) {
      return;
    }
    ids[index] = other;
    ids[target] = current;
    void reorder.run(user.id, { assignment_ids: ids }, user.etag).then((result) => {
      if (result !== undefined) {
        toast.show(t('console.user.accounts.moved'));
        reload();
      }
    });
  };

  const actionError = enable.error ?? reorder.error ?? update.error ?? removeMember.error;

  const reloadAfterConflict = (): void => {
    enable.clear();
    reorder.clear();
    update.clear();
    removeMember.clear();
    reload();
  };

  return (
    <div className="stack">
      <div className="page-head">
        <div className="profile-head">
          <Avatar name={user.display_name} size="lg" src={avatarSrc(user.id, picture)} />
          <div>
            <h1>{user.display_name}</h1>
            <div className="row row-wrap">
              <span>{user.email}</span>
              <UserStatusBadge user={user} />
            </div>
          </div>
        </div>
        <div className="actions">
          <Button
            icon="key"
            onClick={() => {
              setDialog('reset');
            }}
          >
            {t('console.user.reset_password')}
          </Button>
          {disabled ? null : (
            <Button
              variant="danger-ghost"
              icon="x"
              onClick={() => {
                setDialog('disable');
              }}
            >
              {t('console.user.disable')}
            </Button>
          )}
        </div>
      </div>
      {actionError === null ? null : (
        <ErrorBanner error={actionError} title={user.display_name} onReload={reloadAfterConflict} />
      )}
      {disabled ? (
        <Banner
          tone="warning"
          role="status"
          title={t('console.user.disabled.title')}
          actions={
            <Button
              busy={enable.busy}
              onClick={() => {
                void enable.run(user.id).then((result) => {
                  if (result !== undefined) {
                    toast.show(t('console.users.enabled'));
                    reload();
                  }
                });
              }}
            >
              {t('console.user.enable')}
            </Button>
          }
        >
          <span>{t('console.user.disabled.body')}</span>
        </Banner>
      ) : null}
      <div className="two-col">
        <div className="stack">
          <Card
            title={t('console.user.profile')}
            actions={
              <Button
                size="sm"
                icon="pencil"
                onClick={() => {
                  setDialog('edit');
                }}
              >
                {t('console.common.edit')}
              </Button>
            }
          >
            <div className="card-body stack">
              <AvatarControl
                user={user}
                picture={picture}
                onChanged={(next) => {
                  setOverride({ base: user.avatar, value: next });
                  reload();
                }}
              />
              <dl className="dl">
                <dt>{t('console.users.field.display_name')}</dt>
                <dd>{user.display_name}</dd>
                <dt>{t('console.users.field.email')}</dt>
                <dd>{user.email}</dd>
                <dt>{t('console.users.field.extension')}</dt>
                <dd className="num">{user.attributes.extension ?? t('console.common.none')}</dd>
                <dt>{t('console.user.created')}</dt>
                <dd className="num">{formatDateTime(user.created_at)}</dd>
              </dl>
            </div>
          </Card>
          <Card
            title={t('console.user.accounts')}
            actions={
              <LinkButton size="sm" icon="plus" to="/accounts">
                {t('console.user.assign_account')}
              </LinkButton>
            }
          >
            <div className="card-body stack">
              <p className="hint">{t('console.user.accounts.hint')}</p>
              {user.accounts.length === 0 ? (
                <p className="muted">{t('console.user.accounts.empty')}</p>
              ) : (
                <ol className="order-list">
                  {user.accounts.map((entry, index) => (
                    <li key={entry.assignment_id}>
                      <span className="pos">{index + 1}</span>
                      <div>
                        <strong>{entry.account.label}</strong>
                        <span className="mono">{entry.account.aor}</span>
                        <span>
                          {entry.via.type === 'user'
                            ? t('console.user.accounts.direct')
                            : t('console.user.accounts.via_group', { group: entry.via.group.name })}
                        </span>
                      </div>
                      <div className="btns">
                        <IconButton
                          icon="sort-asc"
                          label={t('console.common.move_up')}
                          disabled={index === 0 || reorder.busy}
                          onClick={() => {
                            move(index, -1);
                          }}
                        />
                        <IconButton
                          icon="sort-desc"
                          label={t('console.common.move_down')}
                          disabled={index === user.accounts.length - 1 || reorder.busy}
                          onClick={() => {
                            move(index, 1);
                          }}
                        />
                      </div>
                    </li>
                  ))}
                </ol>
              )}
              {user.accounts.some((entry) => entry.via.type === 'group') ? (
                <p className="hint">{t('console.user.account_via_group_move')}</p>
              ) : null}
            </div>
          </Card>
          <Card
            title={t('console.users.field.groups')}
            actions={
              <Button
                size="sm"
                icon="plus"
                onClick={() => {
                  setDialog('group');
                }}
              >
                {t('console.user.add_to_group')}
              </Button>
            }
          >
            <div className="card-body row row-wrap">
              {user.groups.length === 0 ? (
                <span className="muted">{t('console.user.groups.empty')}</span>
              ) : (
                user.groups.map((group) => (
                  <Chip key={group.id}>
                    {group.name}
                    <IconButton
                      icon="x"
                      className="chip-remove"
                      label={t('console.user.remove_from_group', { group: group.name })}
                      onClick={() => {
                        void removeMember.run(group.id, user.id).then((result) => {
                          if (result !== undefined) {
                            toast.show(t('console.groups.member_removed'));
                            reload();
                          }
                        });
                      }}
                    />
                  </Chip>
                ))
              )}
            </div>
          </Card>
        </div>
        <div className="stack">
          <Card title={t('console.nav.devices')}>
            {user.devices.length === 0 ? (
              <p className="panel-empty">{t('console.user.devices.empty')}</p>
            ) : (
              <ul className="list">
                {user.devices.map((device) => (
                  <li className="list-row" key={device.id}>
                    <span className="avatar avatar-square">
                      <Icon name="laptop" />
                    </span>
                    <div className="flex-1 grid-gap-1">
                      <strong className="text-body">{deviceName(device)}</strong>
                      <span className="muted">
                        {t('console.devices.summary', {
                          os: `${platformLabel(device.platform)}${device.os_version === null ? '' : ` ${device.os_version}`}`,
                          version: device.app_version,
                        })}
                      </span>
                      <span className="muted">
                        {t('console.devices.last_seen', { when: formatDateTime(device.last_seen) })}
                      </span>
                    </div>
                    {device.status === 'revoked' ? (
                      <Badge>{t('console.status.revoked')}</Badge>
                    ) : (
                      <Button
                        size="sm"
                        variant="danger-ghost"
                        onClick={() => {
                          setRevoking(device);
                        }}
                      >
                        {t('console.devices.revoke')}
                      </Button>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </Card>
          <Card title={t('console.user.sign_in')}>
            <div className="card-body stack">
              <dl className="dl">
                <dt>{t('console.methods.password.name')}</dt>
                <dd>
                  {user.password_changed_at === null
                    ? t('console.accounts.password.missing')
                    : t('console.user.password_set', {
                        when: formatDateTime(user.password_changed_at),
                      })}
                </dd>
                <dt>{t('console.user.failed_attempts')}</dt>
                <dd className="num">{user.failed_attempts}</dd>
              </dl>
              <Switch
                label={t('console.user.require_change')}
                plainLabel
                checked={user.must_change_password}
                disabled={update.busy}
                onCheckedChange={(checked) => {
                  void update
                    .run(user.id, { must_change_password: checked }, user.etag)
                    .then((result) => {
                      if (result !== undefined) {
                        toast.show(t('console.user.must_change_updated'));
                        reload();
                      }
                    });
                }}
              />
            </div>
          </Card>
          <Card
            title={t('console.user.activity')}
            actions={
              <Link to={`/audit?q=${encodeURIComponent(user.display_name)}`}>
                {t('console.user.activity.all')}
              </Link>
            }
          >
            {user.activity.length === 0 ? (
              <p className="panel-empty">{t('console.user.activity.empty')}</p>
            ) : (
              <ul className="list">
                {user.activity.map((entry) => (
                  <li className="list-row" key={entry.id}>
                    <span className="num muted min-w-140">{formatDateTime(entry.time)}</span>
                    <span>{auditActionLabel(entry)}</span>
                  </li>
                ))}
              </ul>
            )}
          </Card>
        </div>
      </div>
      {dialog === 'edit' ? (
        <EditProfileDialog
          user={user}
          onClose={() => {
            setDialog(null);
          }}
          onSaved={() => {
            setDialog(null);
            reload();
          }}
        />
      ) : null}
      {dialog === 'disable' ? (
        <DisableUserDialog
          user={user}
          onClose={() => {
            setDialog(null);
          }}
          onDone={() => {
            setDialog(null);
            reload();
          }}
        />
      ) : null}
      {dialog === 'reset' ? (
        <ResetPasswordDialog
          user={user}
          onClose={() => {
            setDialog(null);
          }}
          onDone={(result) => {
            setDialog(null);
            if (result.one_time_password !== null) {
              setRevealed({ name: user.display_name, password: result.one_time_password });
            }
            reload();
          }}
        />
      ) : null}
      {dialog === 'group' ? (
        <AddToGroupDialog
          user={user}
          groups={groups.data?.items ?? []}
          onClose={() => {
            setDialog(null);
          }}
          onAdded={() => {
            setDialog(null);
            reload();
          }}
        />
      ) : null}
      {revoking === null ? null : (
        <RevokeDeviceDialog
          device={revoking}
          onClose={() => {
            setRevoking(null);
          }}
          onDone={(device) => {
            setRevoking(null);
            toast.show(
              t('console.devices.revoked_toast', {
                device: deviceName(device),
                name: device.user.display_name,
              }),
            );
            reload();
          }}
        />
      )}
      {revealed === null ? null : (
        <OneTimePasswordDialog
          name={revealed.name}
          password={revealed.password}
          onClose={() => {
            setRevealed(null);
          }}
        />
      )}
    </div>
  );
}

export function UserPage() {
  const { id = '' } = useParams();
  const api = useApi();
  const user = useResource(`user|${id}`, () => api.getUser(id));
  usePageTitle(user.data?.display_name ?? t('console.user.loading'));
  const notFound = user.status === 'error' && isApiError(user.error) && user.error.status === 404;
  return (
    <>
      <Breadcrumb
        items={[
          { label: t('console.nav.users'), to: '/users' },
          { label: user.data?.display_name ?? t('console.common.loading') },
        ]}
      />
      {user.data !== null ? (
        <UserContent user={user.data} reload={user.reload} />
      ) : notFound ? (
        <EmptyState
          icon="user"
          title={t('console.user.not_found.title')}
          body={t('console.user.not_found.body')}
          actions={<LinkButton to="/users">{t('console.user.back')}</LinkButton>}
        />
      ) : user.status === 'error' ? (
        <ErrorState
          title={t('console.user.error.title')}
          error={user.error}
          onRetry={user.reload}
        />
      ) : (
        <CardSkeleton label={t('console.user.loading')} />
      )}
    </>
  );
}

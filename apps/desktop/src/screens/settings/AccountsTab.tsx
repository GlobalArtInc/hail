import { useState } from 'react';
import type { MouseEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import type { Account, AppSnapshot } from '../../backend/types';
import {
  Badge,
  Banner,
  Button,
  EmptyState,
  Icon,
  IconButton,
  Select,
  SecretField,
  StatusDot,
  Switch,
  TextField,
  Tooltip,
} from '../../design';
import { useLocale, useT } from '../../i18n/react';
import { formatClock } from '../../i18n';
import { hrefFor, useNavigate } from '../../router/route';
import { ACCOUNT_STATUS_KEYS, dotFor } from '../../shell/status';
import { AddAccountSheet } from './AddAccountSheet';
import { SignOutSheet } from './SignOutSheet';
import { SettingsFrame } from './SettingsFrame';

interface AccountListItemProps {
  readonly account: Account;
  readonly current: boolean;
  readonly onSelect: () => void;
}

interface AccountDetailProps {
  readonly account: Account;
  readonly snapshot: AppSnapshot;
}

function AccountListItem({ account, current, onSelect }: AccountListItemProps) {
  const t = useT();
  return (
    <a
      href={hrefFor('settings-accounts')}
      aria-current={current ? 'true' : undefined}
      onClick={(event: MouseEvent<HTMLAnchorElement>) => {
        event.preventDefault();
        onSelect();
      }}
    >
      <StatusDot tone={dotFor(account)} />
      <strong>{account.label}</strong>
      {account.kind === 'provisioned' ? <Icon name="lock" /> : null}
      <small>{t(ACCOUNT_STATUS_KEYS[account.status])}</small>
    </a>
  );
}

interface LockedValueProps {
  readonly children: string;
  readonly mono?: boolean | undefined;
}

interface AccountIdProps {
  readonly accountId: string;
}

interface PersonalDetailProps {
  readonly account: Account;
}

function LockedValue({ children, mono }: LockedValueProps) {
  return (
    <span className="locked">
      <Icon name="lock" />
      <span className={mono === true ? 'mono' : undefined}>{children}</span>
    </span>
  );
}

function ManagedDetail({ account, snapshot }: AccountDetailProps) {
  const t = useT();
  const locale = useLocale();
  const actions = useActions();
  const org = snapshot.user?.organisation ?? '';
  return (
    <>
      <div className="row">
        <h2 className="grow">{account.label}</h2>
        <Badge icon="lock">{t('app.settings.accounts.managed', { org })}</Badge>
      </div>
      <div className="form-rows">
        <span className="label">{t('app.settings.accounts.address')}</span>
        <LockedValue mono>{account.address}</LockedValue>
        <span className="label">{t('app.settings.accounts.auth_user')}</span>
        <LockedValue mono>{account.authUser ?? account.address}</LockedValue>
        <span className="label">{t('app.settings.accounts.server')}</span>
        <LockedValue>{account.serverLabel}</LockedValue>
        <span className="label">{t('app.settings.accounts.security')}</span>
        <LockedValue>
          {t('app.settings.accounts.security_value', {
            transport: t('app.transport.tls'),
            encryption: t('app.srtp.required').toLocaleLowerCase(locale),
          })}
        </LockedValue>
        <span className="label">{t('app.settings.accounts.status')}</span>
        <span className="row">
          <StatusDot tone={dotFor(account)} />
          <span>
            {account.status === 'registered' && account.registeredSinceMs !== null
              ? t('app.settings.accounts.registered_since', {
                  time: formatClock(account.registeredSinceMs, locale),
                })
              : t(ACCOUNT_STATUS_KEYS[account.status])}
          </span>
        </span>
        <span className="label">{t('app.settings.accounts.ring')}</span>
        <span>
          <Switch
            label={t('app.settings.accounts.ring')}
            checked={account.ringEnabled}
            onChange={(enabled) => {
              actions.setAccountRing(account.id, enabled);
            }}
          />
        </span>
        <span className="label">{t('app.settings.accounts.ringtone')}</span>
        <span>
          <Select
            id="ringtone"
            value="chime"
            options={[{ value: 'chime', label: t('app.ringtone.chime') }]}
            onChange={() => undefined}
          />
        </span>
      </div>
      <p className="hint">{t('app.settings.accounts.managed_hint')}</p>
    </>
  );
}

function PersonalDetail({ account }: PersonalDetailProps) {
  const t = useT();
  const actions = useActions();
  const [saved, setSaved] = useState(false);
  return (
    <form
      className="stack"
      onSubmit={(event) => {
        event.preventDefault();
        setSaved(true);
      }}
    >
      <h2>{account.label}</h2>
      <div className="form-rows">
        <TextField row label={t('app.settings.accounts.label')} defaultValue={account.label} />
        <TextField
          row
          label={t('app.settings.accounts.address')}
          mono
          defaultValue={account.address}
        />
        <TextField
          row
          label={t('app.settings.accounts.auth_user')}
          mono
          placeholder={t('app.settings.accounts.auth_same')}
        />
        <SecretField
          row
          label={t('app.settings.accounts.password')}
          hint={t('app.settings.accounts.keychain')}
          defaultValue="xxxxxxxxxxxx"
        />
        <TextField
          row
          label={t('app.settings.accounts.proxy')}
          mono
          placeholder={t('app.optional')}
        />
        <label className="label" htmlFor="account-transport">
          {t('app.settings.accounts.transport')}
        </label>
        <span>
          <Select
            id="account-transport"
            value="tls"
            options={[{ value: 'tls', label: t('app.transport.tls') }]}
            onChange={() => undefined}
          />
        </span>
        <label className="label" htmlFor="account-encryption">
          {t('app.settings.accounts.encryption')}
        </label>
        <span>
          <Select
            id="account-encryption"
            value="required"
            options={[{ value: 'required', label: t('app.srtp.required') }]}
            onChange={() => undefined}
          />
        </span>
        <span className="label">{t('app.settings.accounts.receive')}</span>
        <span>
          <Switch
            label={t('app.settings.accounts.receive')}
            checked={account.ringEnabled}
            onChange={(enabled) => {
              actions.setAccountRing(account.id, enabled);
            }}
          />
        </span>
      </div>
      {saved ? (
        <Banner tone="info" icon="info" role="status">
          {t('app.settings.accounts.save_unavailable')}
        </Banner>
      ) : null}
      <div className="row">
        <Button
          variant="danger-ghost"
          onClick={() => {
            actions.removeAccount(account.id);
          }}
        >
          {t('app.settings.accounts.remove')}
        </Button>
        <span className="spacer" />
        <Button variant="primary" type="submit">
          {t('app.save')}
        </Button>
      </div>
    </form>
  );
}

export function AccountsTab() {
  const t = useT();
  const snapshot = useSnapshot();
  const navigate = useNavigate();
  const [chosenId, setChosenId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [signingOut, setSigningOut] = useState(false);
  const accounts = snapshot.accounts;
  const selected = accounts.find((account) => account.id === chosenId) ?? accounts[0] ?? null;
  const provisioned = accounts.filter((account) => account.kind === 'provisioned');
  const personal = accounts.filter((account) => account.kind === 'personal');
  const signedIn = snapshot.session === 'signed-in';
  const policyDenied = !snapshot.settings.personalAccountsAllowed;
  const user = snapshot.user;
  const removable = selected !== null && selected.kind === 'personal';

  return (
    <SettingsFrame route="settings-accounts">
      <div className="prefs-split">
        <nav className="prefs-list" aria-label={t('app.settings.tab.accounts')}>
          {provisioned.length > 0 ? (
            <>
              <p className="side-section">
                {t('app.settings.accounts.from_org', { org: user?.organisation ?? '' })}
              </p>
              {provisioned.map((account) => (
                <AccountListItem
                  key={account.id}
                  account={account}
                  current={account.id === selected?.id}
                  onSelect={() => {
                    setChosenId(account.id);
                  }}
                />
              ))}
            </>
          ) : null}
          {personal.length > 0 ? (
            <>
              <p className="side-section">{t('app.settings.accounts.personal')}</p>
              {personal.map((account) => (
                <AccountListItem
                  key={account.id}
                  account={account}
                  current={account.id === selected?.id}
                  onSelect={() => {
                    setChosenId(account.id);
                  }}
                />
              ))}
            </>
          ) : null}
          <div className="list-foot">
            <IconButton
              icon="plus"
              size="sm"
              label={t('app.settings.accounts.add')}
              disabled={policyDenied}
              onClick={() => {
                setAdding(true);
              }}
            />
            {removable ? (
              <IconButtonRemove accountId={selected.id} />
            ) : (
              <Tooltip
                text={t('app.settings.accounts.remove_managed')}
                label={t('app.settings.accounts.remove')}
                disabled
              >
                {(describedBy) => (
                  <IconButton
                    icon="minus"
                    size="sm"
                    label={t('app.settings.accounts.remove')}
                    aria-disabled="true"
                    aria-describedby={describedBy}
                    disabled
                  />
                )}
              </Tooltip>
            )}
          </div>
        </nav>
        <div className="prefs-detail">
          {snapshot.session === 'personal-only' ? (
            <Banner
              icon="globe"
              title={t('app.settings.accounts.no_server.title')}
              actions={
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => {
                    navigate('signin');
                  }}
                >
                  {t('app.settings.accounts.sign_in')}
                </Button>
              }
            >
              {t('app.settings.accounts.no_server.body')}
            </Banner>
          ) : null}
          {selected === null ? (
            <EmptyState
              icon="contact"
              title={t('app.settings.accounts.none.title')}
              body={t('app.settings.accounts.none.body')}
            />
          ) : selected.kind === 'provisioned' ? (
            <>
              {selected.status === 'needs-update' ? (
                <Banner
                  tone="warning"
                  icon="triangle-alert"
                  title={t('app.account_update.title')}
                  actions={
                    <a className="btn btn-sm" href={hrefFor('settings-about')}>
                      {t('app.update.check')}
                    </a>
                  }
                >
                  {t('app.settings.accounts.update.body', {
                    version: snapshot.update.currentVersion,
                  })}
                </Banner>
              ) : null}
              <ManagedDetail account={selected} snapshot={snapshot} />
            </>
          ) : policyDenied ? (
            <>
              <h2>{selected.label}</h2>
              <Banner tone="info" icon="info" title={t('app.settings.accounts.denied.title')}>
                {t('app.settings.accounts.denied.body', {})}
              </Banner>
            </>
          ) : (
            <PersonalDetail key={selected.id} account={selected} />
          )}
          {signedIn ? (
            <div className="banner banner-footer">
              <Icon name="user" />
              <div className="banner-body">
                <span>
                  {user === null
                    ? t('app.settings.accounts.signed_in_unknown')
                    : user.email === ''
                      ? t('app.settings.accounts.signed_in_server', { server: user.server })
                      : t('app.settings.accounts.signed_in', {
                          server: user.server,
                          user: user.email,
                        })}
                </span>
              </div>
              <div className="actions">
                <Button
                  size="sm"
                  onClick={() => {
                    setSigningOut(true);
                  }}
                >
                  {t('app.settings.accounts.sign_out')}
                </Button>
              </div>
            </div>
          ) : null}
        </div>
      </div>
      {adding ? (
        <AddAccountSheet
          onClose={() => {
            setAdding(false);
          }}
        />
      ) : null}
      {signingOut ? (
        <SignOutSheet
          organisation={user?.organisation ?? ''}
          onClose={() => {
            setSigningOut(false);
          }}
        />
      ) : null}
    </SettingsFrame>
  );
}

function IconButtonRemove({ accountId }: AccountIdProps) {
  const t = useT();
  const actions = useActions();
  return (
    <IconButton
      icon="minus"
      size="sm"
      label={t('app.settings.accounts.remove')}
      onClick={() => {
        actions.removeAccount(accountId);
      }}
    />
  );
}

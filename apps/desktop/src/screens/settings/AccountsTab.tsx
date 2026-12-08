import { useState } from 'react';
import type { MouseEvent } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import type { Account, AppSnapshot } from '../../backend/types';
import {
  Banner,
  Button,
  EmptyState,
  Icon,
  IconButton,
  Spinner,
  StatusDot,
  Tooltip,
} from '../../design';
import { useT } from '../../i18n/react';
import { hrefFor, useNavigate } from '../../router/route';
import { ACCOUNT_STATUS_KEYS, dotFor } from '../../shell/status';
import { AddAccountSheet } from './AddAccountSheet';
import { ManagedAccountDetail } from './ManagedAccountDetail';
import { ManualAccountEditor } from './ManualAccountEditor';
import { SettingsFrame } from './SettingsFrame';
import { SignOutSheet } from './SignOutSheet';

interface AccountListItemProps {
  readonly account: Account;
  readonly current: boolean;
  readonly onSelect: () => void;
}

interface AccountSectionProps {
  readonly heading: string;
  readonly accounts: readonly Account[];
  readonly selectedKey: string | null;
  readonly onSelect: (key: string) => void;
}

interface RemoveSelectedProps {
  readonly account: Account | null;
}

interface DetailProps {
  readonly snapshot: AppSnapshot;
  readonly selected: Account | null;
  readonly blockedByPolicy: boolean;
}

export function accountKey(account: Account): string {
  return `${account.kind}:${account.id}`;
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

function AccountSection({ heading, accounts, selectedKey, onSelect }: AccountSectionProps) {
  if (accounts.length === 0) {
    return null;
  }
  return (
    <>
      <p className="side-section">{heading}</p>
      {accounts.map((account) => (
        <AccountListItem
          key={accountKey(account)}
          account={account}
          current={accountKey(account) === selectedKey}
          onSelect={() => {
            onSelect(accountKey(account));
          }}
        />
      ))}
    </>
  );
}

function AccountDetail({ snapshot, selected, blockedByPolicy }: DetailProps) {
  const t = useT();
  if (snapshot.core.status === 'failed') {
    return (
      <EmptyState
        error
        icon="circle-alert"
        title={t('app.settings.accounts.core_failed.title')}
        body={t('app.settings.accounts.core_failed.body')}
      />
    );
  }
  if (snapshot.core.status !== 'running') {
    return (
      <p className="row center" role="status">
        <Spinner />
        <span>{t('app.settings.accounts.loading')}</span>
      </p>
    );
  }
  if (selected === null) {
    return blockedByPolicy ? null : (
      <EmptyState
        icon="contact"
        title={t('app.settings.accounts.none.title')}
        body={t('app.settings.accounts.none.body')}
      />
    );
  }
  if (selected.kind === 'provisioned') {
    return (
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
            {t('app.settings.accounts.update.body', { version: snapshot.update.currentVersion })}
          </Banner>
        ) : null}
        <ManagedAccountDetail account={selected} />
      </>
    );
  }
  return selected.manual === null ? null : (
    <ManualAccountEditor
      key={accountKey(selected)}
      account={selected}
      details={selected.manual}
      viewOnly={snapshot.settings.personalAccountsViewOnly}
    />
  );
}

function RemoveSelected({ account }: RemoveSelectedProps) {
  const t = useT();
  const actions = useActions();
  if (account !== null && account.kind === 'personal') {
    return (
      <IconButton
        icon="minus"
        size="sm"
        label={t('app.settings.accounts.remove')}
        onClick={() => {
          actions.removeAccount(account.id);
        }}
      />
    );
  }
  return (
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
  );
}

export function AccountsTab() {
  const t = useT();
  const snapshot = useSnapshot();
  const navigate = useNavigate();
  const [chosenKey, setChosenKey] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [signingOut, setSigningOut] = useState(false);
  const policyDenied = !snapshot.settings.personalAccountsAllowed;
  const viewOnly = !policyDenied && snapshot.settings.personalAccountsViewOnly;
  const hiddenByPolicy = (account: Account) =>
    account.kind === 'personal' && (policyDenied || account.status === 'off-by-policy');
  const shown = snapshot.accounts.filter((account) => !hiddenByPolicy(account));
  const blockedByPolicy = snapshot.accounts.some(hiddenByPolicy) || policyDenied;
  const selected = shown.find((account) => accountKey(account) === chosenKey) ?? shown[0] ?? null;
  const provisioned = shown.filter((account) => account.kind === 'provisioned');
  const personal = shown.filter((account) => account.kind === 'personal');
  const signedIn = snapshot.session === 'signed-in';
  const user = snapshot.user;
  const organisation = user?.organisation ?? null;
  const select = (key: string) => {
    setChosenKey(key);
  };

  return (
    <SettingsFrame route="settings-accounts">
      <div className="prefs-split">
        <nav className="prefs-list" aria-label={t('app.settings.tab.accounts')}>
          <AccountSection
            heading={
              organisation === null
                ? t('app.settings.accounts.from_org_unnamed')
                : t('app.settings.accounts.from_org', { org: organisation })
            }
            accounts={provisioned}
            selectedKey={selected === null ? null : accountKey(selected)}
            onSelect={select}
          />
          <AccountSection
            heading={t('app.settings.accounts.personal')}
            accounts={personal}
            selectedKey={selected === null ? null : accountKey(selected)}
            onSelect={select}
          />
          <div className="list-foot">
            {viewOnly ? (
              <Tooltip
                text={t('app.settings.accounts.add_view_only')}
                label={t('app.settings.accounts.add')}
                disabled
              >
                {(describedBy) => (
                  <IconButton
                    icon="plus"
                    size="sm"
                    label={t('app.settings.accounts.add')}
                    aria-disabled="true"
                    aria-describedby={describedBy}
                    disabled
                  />
                )}
              </Tooltip>
            ) : (
              <IconButton
                icon="plus"
                size="sm"
                label={t('app.settings.accounts.add')}
                disabled={policyDenied}
                onClick={() => {
                  setAdding(true);
                }}
              />
            )}
            <RemoveSelected account={selected} />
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
          {snapshot.network === 'offline' ? (
            <Banner tone="warning" icon="wifi-off" role="status">
              {t('app.settings.accounts.offline')}
            </Banner>
          ) : null}
          {blockedByPolicy ? (
            <Banner tone="info" icon="info" title={t('app.settings.accounts.denied.title')}>
              {t('app.settings.accounts.denied.hidden')}
            </Banner>
          ) : null}
          <AccountDetail
            snapshot={snapshot}
            selected={selected}
            blockedByPolicy={blockedByPolicy}
          />
          {signedIn ? (
            <div className="banner banner-footer">
              <Icon name="user" />
              <div className="banner-body">
                <span>
                  {user === null
                    ? t('app.settings.accounts.signed_in_org')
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
          organisation={organisation}
          onClose={() => {
            setSigningOut(false);
          }}
        />
      ) : null}
    </SettingsFrame>
  );
}

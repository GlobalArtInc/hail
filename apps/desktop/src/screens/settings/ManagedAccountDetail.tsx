import { useActions, useSnapshot } from '../../backend/react';
import type { Account } from '../../backend/types';
import { Badge, Icon, Select, StatusDot, Switch } from '../../design';
import { formatClock } from '../../i18n';
import { useLocale, useT } from '../../i18n/react';
import { ACCOUNT_STATUS_KEYS, dotFor } from '../../shell/status';
import { RegistrationNotice } from './AccountNotices';
import { useUnreleasedControls } from './capabilities';

interface ManagedAccountDetailProps {
  readonly account: Account;
}

interface LockedValueProps {
  readonly children: string;
  readonly mono?: boolean | undefined;
}

function LockedValue({ children, mono }: LockedValueProps) {
  return (
    <span className="locked">
      <Icon name="lock" />
      <span className={mono === true ? 'mono' : undefined}>{children}</span>
    </span>
  );
}

export function ManagedAccountDetail({ account }: ManagedAccountDetailProps) {
  const t = useT();
  const locale = useLocale();
  const actions = useActions();
  const snapshot = useSnapshot();
  const unreleased = useUnreleasedControls();
  const org = snapshot.user?.organisation ?? null;
  return (
    <>
      <div className="row">
        <h2 className="grow">{account.label}</h2>
        <Badge icon="lock">
          {org === null
            ? t('app.settings.accounts.managed_unnamed')
            : t('app.settings.accounts.managed', { org })}
        </Badge>
      </div>
      <RegistrationNotice account={account} />
      <div className="form-rows">
        <span className="label">{t('app.settings.accounts.address')}</span>
        <LockedValue mono>{account.address}</LockedValue>
        <span className="label">{t('app.settings.accounts.auth_user')}</span>
        <LockedValue mono>{account.authUser ?? account.address}</LockedValue>
        {account.serverLabel === '' ? null : (
          <>
            <span className="label">{t('app.settings.accounts.server')}</span>
            <LockedValue>{account.serverLabel}</LockedValue>
          </>
        )}
        {unreleased ? (
          <>
            <span className="label">{t('app.settings.accounts.security')}</span>
            <LockedValue>
              {t('app.settings.accounts.security_value', {
                transport: t('app.transport.tls'),
                encryption: t('app.srtp.required').toLocaleLowerCase(locale),
              })}
            </LockedValue>
          </>
        ) : null}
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
        {unreleased ? (
          <>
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
          </>
        ) : null}
      </div>
      <p className="hint">
        {t(
          unreleased
            ? 'app.settings.accounts.managed_hint'
            : 'app.settings.accounts.managed_hint_locked',
        )}
      </p>
    </>
  );
}

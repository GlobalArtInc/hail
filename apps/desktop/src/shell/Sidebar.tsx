import { useAvatarUrl, useSnapshot } from '../backend/react';
import type { UserProfile } from '../backend/types';
import { Avatar, Counter, Icon, IconButton, SidebarItem, StatusDot } from '../design';
import { formatDuration } from '../i18n';
import { useLocale, useT } from '../i18n/react';
import { hrefFor, useNavigate } from '../router/route';
import type { RouteName } from '../router/route';
import { useStagedSections } from './stage';
import { dotFor, failureLabelKey } from './status';

interface SidebarProps {
  readonly route: RouteName;
}

interface Identity {
  readonly avatar: string | null;
  readonly title: string | null;
  readonly subtitle: string | null;
}

function identityOf(user: UserProfile | null): Identity | null {
  if (user === null) {
    return null;
  }
  if (user.name !== '') {
    return {
      avatar: user.name,
      title: user.name,
      subtitle: user.email === '' ? user.server : user.email,
    };
  }
  if (user.email !== '') {
    return { avatar: user.email, title: user.email, subtitle: null };
  }
  return { avatar: null, title: null, subtitle: user.server };
}

export function Sidebar({ route }: SidebarProps) {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const navigate = useNavigate();
  const staged = useStagedSections();
  const focused = snapshot.calls.find((call) => call.id === snapshot.focusedCallId);
  const onCall = snapshot.calls.length > 0 && route !== 'call';
  const identity = identityOf(snapshot.user);
  const avatarUrl = useAvatarUrl(snapshot.user?.id ?? null, snapshot.user?.avatar ?? null);
  return (
    <nav className="side" aria-label={t('app.sidebar.label')}>
      <div className="side-top" data-tauri-drag-region />
      {onCall ? (
        <a className="side-oncall" href={hrefFor('call')}>
          <Icon name="phone-filled" />
          <span>{t('app.sidebar.on_call')}</span>
          <span className="num">{formatDuration(focused?.elapsedSeconds ?? 0, locale)}</span>
        </a>
      ) : null}
      <div className="side-nav">
        <SidebarItem
          href={hrefFor('keypad')}
          icon="keypad"
          label={t('app.nav.keypad')}
          current={route === 'keypad'}
          trailing={
            <span className="side-hint" aria-hidden="true">
              {'⌘1'}
            </span>
          }
        />
        {staged ? (
          <SidebarItem
            href={hrefFor('favourites')}
            icon="star"
            label={t('app.nav.favourites')}
            current={route === 'favourites'}
            trailing={
              <span className="side-hint" aria-hidden="true">
                {'⌘2'}
              </span>
            }
          />
        ) : null}
        <SidebarItem
          href={hrefFor('recents')}
          icon="clock"
          label={t('app.nav.recents')}
          current={route === 'recents'}
          trailing={
            snapshot.newMissedCount > 0 ? (
              <Counter
                count={snapshot.newMissedCount}
                label={t('app.nav.count_new', { count: snapshot.newMissedCount })}
              />
            ) : (
              <span className="side-hint" aria-hidden="true">
                {'⌘3'}
              </span>
            )
          }
        />
        <SidebarItem
          href={hrefFor('directory')}
          icon="book-user"
          label={t('app.nav.directory')}
          current={route === 'directory'}
          trailing={
            <span className="side-hint" aria-hidden="true">
              {'⌘4'}
            </span>
          }
        />
        {staged ? (
          <SidebarItem
            href={hrefFor('voicemail')}
            icon="voicemail"
            label={t('app.nav.voicemail')}
            current={route === 'voicemail'}
            trailing={
              snapshot.voicemailCount > 0 ? (
                <Counter
                  count={snapshot.voicemailCount}
                  label={t('app.nav.count_new', { count: snapshot.voicemailCount })}
                />
              ) : null
            }
          />
        ) : null}
      </div>
      <p className="side-section">{t('app.sidebar.accounts')}</p>
      <div className="side-accounts">
        {snapshot.accounts.map((account) => (
          <a key={account.id} href={hrefFor('settings-accounts')}>
            <StatusDot tone={dotFor(account)} />
            <span>{account.label}</span>
            <small>{t(failureLabelKey(account))}</small>
          </a>
        ))}
      </div>
      <div className="side-user">
        {identity === null ? null : (
          <>
            {identity.avatar === null ? null : <Avatar name={identity.avatar} src={avatarUrl} />}
            <div>
              {identity.title === null ? null : (
                <strong title={identity.title}>{identity.title}</strong>
              )}
              {identity.subtitle === null ? null : (
                <span title={identity.subtitle}>{identity.subtitle}</span>
              )}
            </div>
          </>
        )}
        <IconButton
          icon="settings"
          size="sm"
          label={t('app.settings.open')}
          onClick={() => {
            navigate('settings-accounts');
          }}
        />
      </div>
    </nav>
  );
}

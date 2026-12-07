import type { ReactNode } from 'react';
import { useActions, useSnapshot } from '../backend/react';
import { DevBanner, Icon, IconButton, StatusDot } from '../design';
import { useT } from '../i18n/react';
import { hrefFor, useNavigate } from '../router/route';
import type { RouteName } from '../router/route';
import { Sidebar } from './Sidebar';
import { StatusBanners } from './StatusBanners';
import { RevokedSheet } from './RevokedSheet';
import { useCompact } from './useCompact';
import { useStagedSections } from './stage';
import { canPlaceCall } from './status';
import { CompactTabs } from './CompactTabs';

interface MainFrameProps {
  readonly route: RouteName;
  readonly title: string;
  readonly toolbar?: ReactNode;
  readonly children: ReactNode;
  readonly paneClass?: string | undefined;
}

export function MainFrame({ route, title, toolbar, children, paneClass }: MainFrameProps) {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const navigate = useNavigate();
  const compact = useCompact();
  const staged = useStagedSections();
  const registered = snapshot.accounts.filter((account) => account.status === 'registered').length;
  const dnd = (
    <IconButton
      icon="bell-off"
      label={t('app.dnd')}
      aria-pressed={snapshot.settings.doNotDisturb}
      onClick={() => {
        actions.setDoNotDisturb(!snapshot.settings.doNotDisturb);
      }}
    />
  );
  const paneClassName = `pane${paneClass === undefined ? '' : ` ${paneClass}`}`;

  return (
    <div className={`shell${compact ? ' compact' : ''}`}>
      {compact ? null : <Sidebar route={route} />}
      <div className="win-col">
        {compact ? (
          <div className="win-bar" data-tauri-drag-region>
            <span className="win-title titlebar-lead">{t('app.window.main')}</span>
            <span className="spacer" />
            {dnd}
            {staged ? (
              <IconButton
                icon="voicemail"
                label={t('app.nav.voicemail')}
                onClick={() => {
                  navigate('voicemail');
                }}
              />
            ) : null}
            <IconButton
              icon="settings"
              label={t('app.settings.open')}
              onClick={() => {
                navigate('settings-accounts');
              }}
            />
          </div>
        ) : (
          <div className="win-bar" data-tauri-drag-region>
            <span className="win-title">{title}</span>
            <span className="spacer" />
            {toolbar}
            {dnd}
          </div>
        )}
        {snapshot.devMode ? <DevBanner /> : null}
        {compact ? (
          <a className="compact-status" href={hrefFor('settings-accounts')}>
            <StatusDot tone={canPlaceCall(snapshot) ? 'success' : 'ring'} />
            <span>{t('app.compact.status', { count: registered })}</span>
            <span className="spacer" />
            <Icon name="chevron-right" size="sm" />
          </a>
        ) : null}
        {compact && toolbar !== undefined && toolbar !== null ? (
          <div className="compact-toolbar">{toolbar}</div>
        ) : null}
        <div className={paneClassName}>
          <StatusBanners />
          {children}
        </div>
        {compact ? <CompactTabs route={route} /> : null}
      </div>
      {snapshot.revoked ? <RevokedSheet /> : null}
    </div>
  );
}

import type { ReactNode } from 'react';
import { useSnapshot } from '../../backend/react';
import { DevBanner, IconButton, Tabs } from '../../design';
import type { TabItem } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import { hrefFor, useNavigate } from '../../router/route';
import { ErrorBanner } from '../../shell/ErrorBanner';
import type { RouteName } from '../../router/route';

interface SettingsFrameProps {
  readonly route: RouteName;
  readonly children: ReactNode;
}

const TITLE_KEYS: Readonly<Partial<Record<RouteName, TranslationKey>>> = {
  'settings-accounts': 'app.settings.title.accounts',
  'settings-audio': 'app.settings.title.audio',
  'settings-language': 'app.settings.title.language',
  'settings-about': 'app.settings.title.about',
};

export function SettingsFrame({ route, children }: SettingsFrameProps) {
  const t = useT();
  const snapshot = useSnapshot();
  const navigate = useNavigate();
  const tabs: readonly TabItem[] = [
    {
      href: hrefFor('settings-accounts'),
      icon: 'contact',
      label: t('app.settings.tab.accounts'),
      current: route === 'settings-accounts',
    },
    {
      href: hrefFor('settings-audio'),
      icon: 'volume',
      label: t('app.settings.tab.audio'),
      current: route === 'settings-audio',
    },
    {
      href: hrefFor('settings-language'),
      icon: 'globe',
      label: t('app.settings.tab.language'),
      current: route === 'settings-language',
    },
    {
      href: hrefFor('settings-about'),
      icon: 'info',
      label: t('app.settings.tab.about'),
      current: route === 'settings-about',
    },
  ];
  const titleKey = TITLE_KEYS[route] ?? 'app.settings.open';
  return (
    <div className="settings-shell">
      <div className="win-bar" data-tauri-drag-region>
        <span className="titlebar-lead">
          <IconButton
            icon="arrow-left"
            label={t('app.back')}
            onClick={() => {
              navigate('keypad');
            }}
          />
        </span>
        <span className="win-title">{t(titleKey)}</span>
      </div>
      {snapshot.devMode ? <DevBanner /> : null}
      <ErrorBanner />
      <Tabs label={t('app.settings.sections')} items={tabs} />
      <div className="settings-body">{children}</div>
    </div>
  );
}

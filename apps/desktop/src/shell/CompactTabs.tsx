import { useSnapshot } from '../backend/react';
import { Counter, Icon } from '../design';
import type { IconName } from '../design';
import { useT } from '../i18n/react';
import type { TranslationKey } from '../i18n';
import { hrefFor } from '../router/route';
import type { RouteName } from '../router/route';

interface CompactTabsProps {
  readonly route: RouteName;
}

interface CompactTab {
  readonly route: RouteName;
  readonly icon: IconName;
  readonly label: TranslationKey;
}

const TABS: readonly CompactTab[] = [
  { route: 'keypad', icon: 'keypad', label: 'app.nav.keypad' },
  { route: 'favourites', icon: 'star', label: 'app.nav.favourites' },
  { route: 'recents', icon: 'clock', label: 'app.nav.recents' },
  { route: 'directory', icon: 'book-user', label: 'app.nav.directory' },
];

export function CompactTabs({ route }: CompactTabsProps) {
  const t = useT();
  const snapshot = useSnapshot();
  return (
    <nav className="compact-tabs" aria-label={t('app.sidebar.label')}>
      {TABS.map((tab) => (
        <a
          key={tab.route}
          href={hrefFor(tab.route)}
          aria-current={route === tab.route ? 'page' : undefined}
        >
          <Icon name={tab.icon} />
          <span>{t(tab.label)}</span>
          {tab.route === 'recents' && snapshot.newMissedCount > 0 ? (
            <Counter
              count={snapshot.newMissedCount}
              label={t('app.nav.count_new', { count: snapshot.newMissedCount })}
            />
          ) : null}
        </a>
      ))}
    </nav>
  );
}

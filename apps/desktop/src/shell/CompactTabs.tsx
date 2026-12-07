import { useSnapshot } from '../backend/react';
import { Counter, Icon } from '../design';
import type { IconName } from '../design';
import { useT } from '../i18n/react';
import type { TranslationKey } from '../i18n';
import { useStagedSections } from './stage';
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

const KEYPAD_TAB: CompactTab = { route: 'keypad', icon: 'keypad', label: 'app.nav.keypad' };

const STAGED_TAB: CompactTab = { route: 'favourites', icon: 'star', label: 'app.nav.favourites' };

const LOOKUP_TABS: readonly CompactTab[] = [
  { route: 'recents', icon: 'clock', label: 'app.nav.recents' },
  { route: 'directory', icon: 'book-user', label: 'app.nav.directory' },
];

export function CompactTabs({ route }: CompactTabsProps) {
  const t = useT();
  const snapshot = useSnapshot();
  const tabs = useStagedSections()
    ? [KEYPAD_TAB, STAGED_TAB, ...LOOKUP_TABS]
    : [KEYPAD_TAB, ...LOOKUP_TABS];
  return (
    <nav className="compact-tabs" aria-label={t('app.sidebar.label')}>
      {tabs.map((tab) => (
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

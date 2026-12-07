import { Fragment, Suspense, lazy, useEffect, useRef, useState } from 'react';
import { Link, NavLink, Outlet, useLocation, useNavigate } from 'react-router';
import { errorMessageKey } from '../api/errorText';
import { isApiError } from '../api/errors';
import { Avatar, Badge, DevBanner } from '../components/Display';
import { BrandMark, Icon } from '../components/Icon';
import type { IconName } from '../components/Icon';
import { MenuButton } from '../components/MenuButton';
import type { MenuItem } from '../components/MenuButton';
import { useToast } from '../components/Toast';
import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import { LanguageDialog } from './LanguageDialog';
import { useSession, useSessionContext } from './SessionProvider';
import { useTheme } from './ThemeProvider';
import { brandName, devPanelEnabled } from './config';

const LazyDevPanel = import.meta.env.DEV
  ? lazy(() => import('./DevPanel').then((module) => ({ default: module.DevPanel })))
  : null;

interface NavEntry {
  to: string;
  label: MessageKey;
  icon: IconName;
  end?: boolean;
}

interface NavGroup {
  id: string;
  title: MessageKey | null;
  entries: readonly NavEntry[];
}

const NAVIGATION: readonly NavGroup[] = [
  {
    id: 'top',
    title: null,
    entries: [{ to: '/', label: 'console.nav.overview', icon: 'dashboard', end: true }],
  },
  {
    id: 'people',
    title: 'console.nav.section.people',
    entries: [
      { to: '/users', label: 'console.nav.users', icon: 'user' },
      { to: '/groups', label: 'console.nav.groups', icon: 'users' },
    ],
  },
  {
    id: 'telephony',
    title: 'console.nav.section.telephony',
    entries: [
      { to: '/sip-servers', label: 'console.nav.sip_servers', icon: 'server' },
      { to: '/accounts', label: 'console.nav.accounts', icon: 'contact' },
    ],
  },
  {
    id: 'access',
    title: 'console.nav.section.access',
    entries: [
      { to: '/methods', label: 'console.nav.methods', icon: 'key' },
      { to: '/policies', label: 'console.nav.policies', icon: 'sliders' },
      { to: '/devices', label: 'console.nav.devices', icon: 'laptop' },
    ],
  },
  {
    id: 'records',
    title: 'console.nav.section.records',
    entries: [{ to: '/audit', label: 'console.nav.audit', icon: 'file' }],
  },
];

const APPEARANCE: Record<'system' | 'light' | 'dark', MessageKey> = {
  system: 'console.user_menu.appearance',
  light: 'console.theme.light',
  dark: 'console.theme.dark',
};

const APPEARANCE_ICON: Record<'system' | 'light' | 'dark', IconName> = {
  system: 'moon',
  light: 'sun',
  dark: 'moon',
};

function UserMenu() {
  const session = useSession();
  const { signOut, expire } = useSessionContext();
  const toast = useToast();
  const { theme, cycle } = useTheme();
  const [languageOpen, setLanguageOpen] = useState(false);
  const navigate = useNavigate();
  const items: MenuItem[] = [
    {
      id: 'appearance',
      label: t(APPEARANCE[theme]),
      icon: APPEARANCE_ICON[theme],
      onSelect: cycle,
    },
    {
      id: 'language',
      label: t('console.user_menu.language'),
      icon: 'globe',
      onSelect: () => {
        setLanguageOpen(true);
      },
    },
    {
      id: 'sign-out',
      label: t('console.user_menu.sign_out'),
      icon: 'sign-out',
      separatorBefore: true,
      onSelect: () => {
        void signOut().then(
          () => {
            void navigate('/login');
          },
          (error: unknown) => {
            if (isApiError(error) && error.status === 401) {
              expire();
              return;
            }
            toast.show(
              t('console.user_menu.sign_out_failed', { reason: t(errorMessageKey(error)) }),
            );
          },
        );
      },
    },
  ];
  return (
    <>
      {languageOpen ? (
        <LanguageDialog
          onClose={() => {
            setLanguageOpen(false);
          }}
        />
      ) : null}
      <MenuButton
        label={t('console.user_menu.label')}
        triggerLabel={`${session.admin.display_name} · ${t('console.user_menu.label')}`}
        wrapperClassName="user-menu"
        triggerClassName="user-menu-button"
        trigger={
          <>
            <Avatar name={session.admin.display_name} />
            <span className="user-name">{session.admin.display_name}</span>
            <Icon name="chevron-down" size="sm" />
          </>
        }
        header={
          <p className="menu-meta">
            {t('console.user_menu.signed_in_as', { email: session.admin.email })}
            <br />
            {t('console.roles.admin')}
          </p>
        }
        items={items}
      />
    </>
  );
}

export function AppShell() {
  const session = useSession();
  const location = useLocation();
  const [openedAt, setOpenedAt] = useState<string | null>(null);
  const navOpen = openedAt === location.pathname;
  const setNavOpen = (open: boolean): void => {
    setOpenedAt(open ? location.pathname : null);
  };
  const burgerRef = useRef<HTMLButtonElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const mainRef = useRef<HTMLElement>(null);

  useEffect(() => {
    if (!navOpen) {
      return undefined;
    }
    closeRef.current?.focus();
    const close = (event: KeyboardEvent): void => {
      if (event.key === 'Escape') {
        setOpenedAt(null);
        burgerRef.current?.focus();
      }
    };
    document.addEventListener('keydown', close);
    return () => {
      document.removeEventListener('keydown', close);
    };
  }, [navOpen]);

  return (
    <div
      className="console-root"
      data-dev={session.dev_mode ? 'true' : 'false'}
      data-nav={navOpen ? 'open' : 'closed'}
    >
      <a
        className="skip-link"
        href="#main"
        onClick={(event) => {
          event.preventDefault();
          mainRef.current?.focus();
        }}
      >
        {t('console.common.skip')}
      </a>
      <div className="console-head">
        {session.dev_mode ? <DevBanner /> : null}
        <header className="topbar">
          <button
            ref={burgerRef}
            type="button"
            className="btn btn-ghost btn-icon nav-burger"
            aria-label={t('console.common.menu')}
            aria-controls="sidebar"
            aria-expanded={navOpen}
            onClick={() => {
              setNavOpen(true);
            }}
          >
            <Icon name="menu" />
          </button>
          <Link className="brand" to="/">
            <BrandMark />
            <span>{brandName}</span>
            <span className="brand-sub">{session.organisation_name}</span>
          </Link>
          <span className="spacer" />
          {session.dev_mode ? <Badge tone="dev">{t('common.dev.badge')}</Badge> : null}
          <UserMenu />
        </header>
      </div>
      <div className="layout">
        <button
          type="button"
          className="nav-scrim"
          aria-label={t('console.common.close_menu')}
          tabIndex={-1}
          onClick={() => {
            setNavOpen(false);
          }}
        />
        <nav className="sidebar" id="sidebar" aria-label={t('console.nav.label')}>
          <div className="row justify-end">
            <button
              ref={closeRef}
              type="button"
              className="btn btn-ghost btn-icon sidebar-close"
              aria-label={t('console.common.close_menu')}
              onClick={() => {
                setNavOpen(false);
                burgerRef.current?.focus();
              }}
            >
              <Icon name="x" />
            </button>
          </div>
          {NAVIGATION.map((group) => (
            <Fragment key={group.id}>
              {group.title === null ? null : (
                <p className="nav-title" id={`nav-${group.id}`}>
                  {t(group.title)}
                </p>
              )}
              <ul
                className="nav"
                aria-labelledby={group.title === null ? undefined : `nav-${group.id}`}
              >
                {group.entries.map((entry) => (
                  <li key={entry.to}>
                    <NavLink to={entry.to} end={entry.end === true}>
                      <Icon name={entry.icon} />
                      <span>{t(entry.label)}</span>
                    </NavLink>
                  </li>
                ))}
              </ul>
            </Fragment>
          ))}
          <div className="sidebar-foot">
            <span>{t('console.footer.version', { version: session.server.version })}</span>
            <span className="mono">{session.server.address}</span>
            <a href="/docs/">{t('console.footer.docs')}</a>
          </div>
        </nav>
        <main id="main" className="content" tabIndex={-1} ref={mainRef}>
          <div className="content-inner">
            <Outlet />
          </div>
        </main>
      </div>
      {LazyDevPanel !== null && devPanelEnabled ? (
        <Suspense fallback={null}>
          <LazyDevPanel />
        </Suspense>
      ) : null}
    </div>
  );
}

import { useCallback, useSyncExternalStore } from 'react';
import { MOCK_AVAILABLE } from '../mode';

export type RouteName =
  | 'keypad'
  | 'favourites'
  | 'recents'
  | 'directory'
  | 'voicemail'
  | 'call'
  | 'signin'
  | 'settings-accounts'
  | 'settings-audio'
  | 'settings-language'
  | 'settings-about'
  | 'diagnostics'
  | 'incoming'
  | 'menubar';

export const ROUTE_PATHS: Readonly<Record<RouteName, string>> = {
  keypad: '/keypad',
  favourites: '/favourites',
  recents: '/recents',
  directory: '/directory',
  voicemail: '/voicemail',
  call: '/call',
  signin: '/signin',
  'settings-accounts': '/settings/accounts',
  'settings-audio': '/settings/audio',
  'settings-language': '/settings/language',
  'settings-about': '/settings/about',
  diagnostics: '/diagnostics',
  incoming: '/incoming',
  menubar: '/dev/menubar',
};

export const DEFAULT_ROUTE: RouteName = 'keypad';

const ROUTE_NAMES = Object.keys(ROUTE_PATHS) as readonly RouteName[];

const DEV_ROUTES: readonly RouteName[] = ['menubar'];

export function parseRoute(hash: string, devRoutes: boolean = MOCK_AVAILABLE): RouteName {
  const path = hash.replace(/^#/, '').split('?')[0] ?? '';
  return (
    ROUTE_NAMES.find(
      (name) => ROUTE_PATHS[name] === path && (devRoutes || !DEV_ROUTES.includes(name)),
    ) ?? DEFAULT_ROUTE
  );
}

export function hrefFor(route: RouteName): string {
  return `#${ROUTE_PATHS[route]}`;
}

function subscribe(listener: () => void): () => void {
  window.addEventListener('hashchange', listener);
  return () => {
    window.removeEventListener('hashchange', listener);
  };
}

function currentHash(): string {
  return window.location.hash;
}

export function useRoute(): RouteName {
  return parseRoute(useSyncExternalStore(subscribe, currentHash));
}

export function useNavigate(): (route: RouteName) => void {
  return useCallback((route: RouteName) => {
    window.location.hash = ROUTE_PATHS[route];
  }, []);
}

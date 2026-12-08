import { Suspense, useEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import { BackendProvider, useBackend, useSnapshot } from './backend/react';
import type { HailBackend } from './backend/types';
import { DevPanel, MenuBarPreview } from './dev/entry';
import { I18nProvider, useLocalePreference } from './i18n/react';
import { useNavigate, useRoute } from './router/route';
import type { RouteName } from './router/route';
import { CallScreen } from './screens/call/CallScreen';
import { DiagnosticsScreen } from './screens/diagnostics/DiagnosticsScreen';
import { IncomingStack } from './screens/incoming/IncomingStack';
import { IncomingWindow } from './screens/incoming/IncomingWindow';
import { Dialer } from './screens/main/Dialer';
import { Directory } from './screens/main/Directory';
import { DialPrefillProvider } from './screens/main/prefill';
import { Favourites } from './screens/main/Favourites';
import { Recents } from './screens/main/Recents';
import { Voicemail } from './screens/main/Voicemail';
import { AboutTab } from './screens/settings/AboutTab';
import { AccountsTab } from './screens/settings/AccountsTab';
import { AudioTab } from './screens/settings/AudioTab';
import { LanguageTab } from './screens/settings/LanguageTab';
import { SignInScreen } from './screens/signin/SignInScreen';
import { CallFailureProvider } from './shell/callFailure';
import { CallSounds } from './shell/CallSounds';
import { IncomingSounds } from './shell/IncomingSounds';
import { useStagedSections } from './shell/stage';
import { ThemeProvider } from './theme/ThemeProvider';

interface AppProps {
  readonly backend: HailBackend;
  readonly showDevTools: boolean;
}

const SHORTCUTS: Readonly<Record<string, RouteName>> = {
  '1': 'keypad',
  '3': 'recents',
  '4': 'directory',
  ',': 'settings-accounts',
};

const STAGED_SHORTCUTS: Readonly<Record<string, RouteName>> = {
  '2': 'favourites',
};

const OPEN_ROUTES: readonly RouteName[] = [
  'settings-accounts',
  'settings-audio',
  'settings-language',
  'settings-about',
  'diagnostics',
];

interface ScreenProps {
  readonly route: RouteName;
}

interface LocalizedProps {
  readonly children: ReactNode;
}

function Screen({ route }: ScreenProps) {
  switch (route) {
    case 'keypad':
      return <Dialer />;
    case 'favourites':
      return <Favourites />;
    case 'recents':
      return <Recents />;
    case 'directory':
      return <Directory />;
    case 'voicemail':
      return <Voicemail />;
    case 'call':
      return <CallScreen />;
    case 'settings-accounts':
      return <AccountsTab />;
    case 'settings-audio':
      return <AudioTab />;
    case 'settings-language':
      return <LanguageTab />;
    case 'settings-about':
      return <AboutTab />;
    case 'diagnostics':
      return <DiagnosticsScreen />;
    case 'signin':
      return <SignInScreen />;
    case 'incoming':
      return <IncomingWindow />;
    case 'menubar':
      return MenuBarPreview === null ? null : (
        <Suspense fallback={null}>
          <MenuBarPreview />
        </Suspense>
      );
  }
}

function Routes() {
  const route = useRoute();
  const navigate = useNavigate();
  const backend = useBackend();
  const staged = useStagedSections();
  const snapshot = useSnapshot();
  const previousCalls = useRef(snapshot.calls.length);
  const callCount = snapshot.calls.length;

  useEffect(() => {
    if (callCount > previousCalls.current) {
      navigate('call');
    } else if (callCount === 0 && route === 'call') {
      navigate('keypad');
    }
    previousCalls.current = callCount;
  }, [callCount, route, navigate]);

  useEffect(() => {
    if (
      route === 'signin' &&
      snapshot.session === 'signed-in' &&
      snapshot.signIn.step === 'address'
    ) {
      navigate('keypad');
    }
  }, [route, snapshot.session, snapshot.signIn.step, navigate]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || event.altKey || event.ctrlKey) {
        return;
      }
      if (document.querySelector('[aria-modal="true"]') !== null) {
        return;
      }
      const target = SHORTCUTS[event.key] ?? (staged ? STAGED_SHORTCUTS[event.key] : undefined);
      if (target !== undefined) {
        event.preventDefault();
        navigate(target);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
    };
  }, [navigate, staged]);

  if (route === 'incoming') {
    return (
      <>
        <IncomingSounds />
        <IncomingWindow />
      </>
    );
  }
  const signingIn = snapshot.session === 'needs-sign-in' || snapshot.signIn.step === 'provisioning';
  const showSignIn = route === 'signin' || (signingIn && !OPEN_ROUTES.includes(route));
  return (
    <div className="app">
      <CallSounds />
      <CallFailureProvider>
        <DialPrefillProvider active={!showSignIn}>
          <Screen route={showSignIn ? 'signin' : route} />
        </DialPrefillProvider>
      </CallFailureProvider>
      {backend.kind === 'mock' && !showSignIn ? (
        <div className="incoming-overlay">
          <IncomingStack />
        </div>
      ) : null}
    </div>
  );
}

function Localized({ children }: LocalizedProps) {
  return <I18nProvider preference={useLocalePreference()}>{children}</I18nProvider>;
}

export function App({ backend, showDevTools }: AppProps) {
  return (
    <ThemeProvider>
      <BackendProvider backend={backend}>
        <Localized>
          <Routes />
          {showDevTools && DevPanel !== null ? (
            <Suspense fallback={null}>
              <DevPanel />
            </Suspense>
          ) : null}
        </Localized>
      </BackendProvider>
    </ThemeProvider>
  );
}

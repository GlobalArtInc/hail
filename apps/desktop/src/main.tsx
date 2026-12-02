import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { createBackend, devToolsAvailable, resolveBackendKind } from './backend';
import './design/index.css';
import { applyTheme, readStoredTheme, storeTheme } from './theme/ThemeProvider';
import type { ThemePreference } from './backend/types';

const THEMES: readonly ThemePreference[] = ['system', 'light', 'dark'];

function prepareDevelopment(params: URLSearchParams): void {
  const requested = THEMES.find((theme) => theme === params.get('theme'));
  if (requested !== undefined) {
    storeTheme(requested);
  }
}

async function bootstrap(): Promise<void> {
  const container = document.getElementById('root');
  if (container === null) {
    throw new Error('Root element is missing');
  }
  const kind = resolveBackendKind();
  const showDevTools = devToolsAvailable(kind);
  const params = new URLSearchParams(window.location.search);

  if (showDevTools) {
    prepareDevelopment(params);
  }
  applyTheme(readStoredTheme());

  if ('__TAURI_INTERNALS__' in window) {
    document.documentElement.classList.add('native-controls');
  }

  const backend = await createBackend(
    kind,
    showDevTools ? (params.get('scenario') ?? undefined) : undefined,
  );

  if (showDevTools && params.get('dev') === '1') {
    backend.dev?.setDevMode(true);
  }

  const signInStep = params.get('signin');
  if (showDevTools && signInStep !== null) {
    const step = backend.dev?.signInSteps.find((candidate) => candidate === signInStep);
    if (step !== undefined) {
      backend.dev?.jumpToSignInStep(step);
    }
  }

  createRoot(container).render(
    <StrictMode>
      <App backend={backend} showDevTools={showDevTools} />
    </StrictMode>,
  );
}

void bootstrap();

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { createBackend, devToolsAvailable, resolveBackendKind } from './backend';
import './design/index.css';

const THEME_STORAGE_KEY = 'hail.theme';

function prepareDevelopment(params: URLSearchParams): void {
  const theme = params.get('theme');
  if (theme === 'light' || theme === 'dark' || theme === 'system') {
    window.localStorage.setItem(THEME_STORAGE_KEY, theme);
  }
}

const kind = resolveBackendKind();
const showDevTools = devToolsAvailable(kind);
const params = new URLSearchParams(window.location.search);

if (showDevTools) {
  prepareDevelopment(params);
}

if ('__TAURI_INTERNALS__' in window) {
  document.documentElement.classList.add('native-controls');
}

const backend = createBackend(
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

const container = document.getElementById('root');
if (container === null) {
  throw new Error('Root element is missing');
}

createRoot(container).render(
  <StrictMode>
    <App backend={backend} showDevTools={showDevTools} />
  </StrictMode>,
);

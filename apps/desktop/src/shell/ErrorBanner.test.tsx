import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { act } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { BackendProvider } from '../backend/react';
import { MockBackend } from '../backend/mock/MockBackend';
import { TauriBackend } from '../backend/tauri/TauriBackend';
import { emptySnapshot } from '../backend/snapshot';
import type { BackendErrorCode, HailBackend, PersonalAccountDraft } from '../backend/types';
import { I18nProvider } from '../i18n/react';
import { ErrorBanner } from './ErrorBanner';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string) => Promise<unknown>>(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: () => Promise.resolve(() => undefined),
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }));

const INVALID_DRAFT: PersonalAccountDraft = {
  label: null,
  displayName: null,
  username: 'nope',
  authUser: null,
  domain: '',
  port: null,
  transport: 'tls',
  encryption: 'required',
  password: '',
};

const CODES: readonly BackendErrorCode[] = [
  'core-failed',
  'command-failed',
  'core-event-invalid',
  'not-available',
  'invalid-account',
  'personal-accounts-off',
  'account-unavailable',
];

function backendWithError(code: BackendErrorCode, detail: string | null = null): HailBackend {
  const snapshot = { ...emptySnapshot(), error: { code, detail } };
  const real = new TauriBackend('main');
  return {
    kind: 'tauri',
    actions: real.actions,
    dev: null,
    getSnapshot: () => snapshot,
    historyPage: (query) => real.historyPage(query),
    deleteHistoryEntry: (id) => real.deleteHistoryEntry(id),
    searchDirectory: (query) => real.searchDirectory(query),
    avatarUrl: () => null,
    subscribe: () => () => undefined,
    start: () => Promise.resolve(),
    stop: () => Promise.resolve(),
  };
}

beforeEach(() => {
  bridge.invoke.mockReset();
  bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
});

describe('error banner', () => {
  it('gives every error code its own localized title and body', () => {
    const titles = new Set<string>();
    const bodies = new Set<string>();
    for (const code of CODES) {
      const { unmount } = render(
        <I18nProvider preference="en">
          <BackendProvider backend={backendWithError(code)}>
            <ErrorBanner />
          </BackendProvider>
        </I18nProvider>,
      );
      const alert = screen.getByRole('alert');
      titles.add(alert.querySelector('.banner-title')?.textContent ?? '');
      bodies.add(alert.querySelector('.banner-body > span:not(.banner-title)')?.textContent ?? '');
      unmount();
    }
    expect(titles.size).toBe(CODES.length);
    expect(bodies.size).toBe(CODES.length);
    expect(titles).not.toContain('');
  });

  it.each([
    ['refused', "That can't be done in the call's current state."],
    ['not_found', 'That call or transfer has already ended.'],
    ['unavailable', "Calling isn't available right now. Check your connection and try again."],
    ['failed', "Hail couldn't do that. Try again"],
  ])('explains a refused command with %s', (detail, text) => {
    render(
      <I18nProvider preference="en">
        <BackendProvider backend={backendWithError('command-failed', detail)}>
          <ErrorBanner />
        </BackendProvider>
      </I18nProvider>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent(text);
    expect(screen.getByRole('alert')).toHaveTextContent("That didn't work");
  });

  it('leaves a target the core refuses to the field that holds it', () => {
    render(
      <I18nProvider preference="en">
        <BackendProvider backend={backendWithError('invalid-target')}>
          <ErrorBanner />
        </BackendProvider>
      </I18nProvider>,
    );
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it.each(['#/keypad', '#/settings/accounts', '#/diagnostics'])('shows on %s', (hash) => {
    window.location.hash = hash;
    const backend = new MockBackend('ready');
    render(<App backend={backend} showDevTools={false} />);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    act(() => {
      backend.actions.addPersonalAccount(INVALID_DRAFT);
    });
    expect(screen.getByRole('alert')).toHaveTextContent("That account can't be added");
  });

  it('shows on the sign-in screen', () => {
    window.location.hash = '#/signin';
    const backend = new MockBackend('first-run');
    render(<App backend={backend} showDevTools={false} />);
    act(() => {
      backend.actions.addPersonalAccount(INVALID_DRAFT);
    });
    expect(screen.getByRole('alert')).toHaveTextContent("That account can't be added");
  });

  it('reports a refused sign-in action instead of doing nothing', async () => {
    bridge.invoke.mockImplementation((command) =>
      command === 'signin_discover'
        ? Promise.reject(new Error('invalid_argument'))
        : Promise.resolve({ status: 'running', dataDirReady: true }),
    );
    window.location.hash = '#/signin';
    const user = userEvent.setup();
    render(<App backend={new TauriBackend('main')} showDevTools={false} />);
    await user.type(screen.getByLabelText('Server address or work e-mail'), 'ana@example.com');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByText("That didn't work")).toBeInTheDocument();
    expect(bridge.invoke).toHaveBeenCalledWith('signin_discover', { address: 'ana@example.com' });
  });
});

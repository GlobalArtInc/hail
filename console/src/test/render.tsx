import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { MemoryRouter } from 'react-router';
import axe from 'axe-core';
import { expect } from 'vitest';
import { AppRoutes } from '../App';
import { MockAdminApi } from '../api/mock/MockAdminApi';
import type { Scenario } from '../api/mock/MockAdminApi';
import { ApiProvider } from '../app/ApiProvider';
import { SessionProvider } from '../app/SessionProvider';
import { ThemeProvider } from '../app/ThemeProvider';
import { ToastProvider } from '../components/Toast';

export interface Prepared {
  api: MockAdminApi;
  state: MockState;
}

export interface RouteOptions {
  prepared?: Prepared;
  scenario?: Scenario;
  devMode?: boolean;
  signedIn?: boolean;
}

export interface MockState {
  scenario: Scenario;
  devMode: boolean;
}

const SIGNED_OUT_STORAGE = {
  getItem: (): string => 'signed-out',
  setItem: (): void => undefined,
};

export function createApi(options: RouteOptions = {}): Prepared {
  const state: MockState = {
    scenario: options.scenario ?? 'default',
    devMode: options.devMode ?? false,
  };
  const api = new MockAdminApi({
    latencyMs: 0,
    scenario: () => state.scenario,
    devMode: () => state.devMode,
    storage: options.signedIn === false ? SIGNED_OUT_STORAGE : null,
  });
  return { api, state };
}

export function renderRoute(path: string, options: RouteOptions = {}) {
  const { api, state } = options.prepared ?? createApi(options);
  const user = userEvent.setup();
  const view = render(
    <ApiProvider api={api}>
      <ThemeProvider>
        <ToastProvider>
          <SessionProvider>
            <MemoryRouter initialEntries={[path]}>
              <AppRoutes />
            </MemoryRouter>
          </SessionProvider>
        </ToastProvider>
      </ThemeProvider>
    </ApiProvider>,
  );
  return { api, state, user, ...view };
}

export function renderElement(element: ReactElement) {
  const user = userEvent.setup();
  return { user, ...render(<MemoryRouter>{element}</MemoryRouter>) };
}

export async function expectNoViolations(container: Element): Promise<void> {
  const results = await axe.run(container, {
    rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
  });
  const summary = results.violations.map(
    (violation) =>
      `${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`,
  );
  expect(summary).toEqual([]);
}

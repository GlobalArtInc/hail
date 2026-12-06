import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { MemoryRouter, RouterProvider, createMemoryRouter } from 'react-router';
import axe from 'axe-core';
import { expect } from 'vitest';
import { appRoutes } from '../App';
import type { AdminApi } from '../api/adminApi';
import { MockAdminApi } from '../api/mock/MockAdminApi';
import type { Scenario } from '../api/mock/MockAdminApi';
import { ApiProvider } from '../app/ApiProvider';
import { LocaleProvider } from '../app/LocaleProvider';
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

export function renderApp(path: string, api: AdminApi) {
  const user = userEvent.setup();
  const router = createMemoryRouter(appRoutes, { initialEntries: [path] });
  const view = render(
    <ApiProvider api={api}>
      <ThemeProvider>
        <ToastProvider>
          <SessionProvider>
            <LocaleProvider>
              <RouterProvider router={router} />
            </LocaleProvider>
          </SessionProvider>
        </ToastProvider>
      </ThemeProvider>
    </ApiProvider>,
  );
  return { user, router, ...view };
}

export function renderRoute(path: string, options: RouteOptions = {}) {
  const { api, state } = options.prepared ?? createApi(options);
  return { api, state, ...renderApp(path, api) };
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

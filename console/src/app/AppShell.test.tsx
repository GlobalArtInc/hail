import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { problem } from '../api/errors';
import { createApi, renderRoute } from '../test/render';

describe('app shell', () => {
  it('groups the navigation like the mockups and marks the current page', async () => {
    renderRoute('/users');
    const nav = await screen.findByRole('navigation', { name: 'Main navigation' });
    expect(within(nav).getByRole('link', { name: 'Overview' })).toBeInTheDocument();
    for (const group of ['People', 'Telephony', 'Access', 'Records']) {
      expect(within(nav).getByText(group)).toBeInTheDocument();
    }
    expect(within(nav).getByRole('list', { name: 'People' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Users' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(within(nav).getByRole('link', { name: 'Groups' })).not.toHaveAttribute('aria-current');
    expect(within(nav).getByText('hail.example.com')).toBeInTheDocument();
  });

  it('opens and closes the drawer on narrow screens and returns focus', async () => {
    const { user, container } = renderRoute('/users');
    const burger = await screen.findByRole('button', { name: 'Menu' });
    const root = container.querySelector('.console-root');
    expect(root).toHaveAttribute('data-nav', 'closed');
    expect(burger).toHaveAttribute('aria-expanded', 'false');
    await user.click(burger);
    expect(root).toHaveAttribute('data-nav', 'open');
    expect(burger).toHaveAttribute('aria-expanded', 'true');
    await user.keyboard('{Escape}');
    expect(root).toHaveAttribute('data-nav', 'closed');
    expect(burger).toHaveFocus();
  });

  it('closes the drawer after following a link', async () => {
    const { user, container } = renderRoute('/users');
    await user.click(await screen.findByRole('button', { name: 'Menu' }));
    await user.click(
      within(screen.getByRole('navigation', { name: 'Main navigation' })).getByRole('link', {
        name: 'Groups',
      }),
    );
    expect(await screen.findByRole('heading', { name: 'Groups', level: 1 })).toBeInTheDocument();
    expect(container.querySelector('.console-root')).toHaveAttribute('data-nav', 'closed');
  });

  it('moves focus to the main content from the skip link', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('heading', { name: 'Users', level: 1 });
    await user.click(screen.getByRole('link', { name: 'Skip to content' }));
    expect(document.getElementById('main')).toHaveFocus();
  });

  it('opens the account menu from the keyboard, cycles the theme and signs out', async () => {
    const { user } = renderRoute('/users');
    const trigger = await screen.findByRole('button', { name: 'Rui Costa · Account menu' });
    trigger.focus();
    await user.keyboard('{ArrowDown}');
    const menu = await screen.findByRole('menu', { name: 'Account menu' });
    expect(screen.getByText(/Signed in as rui\.costa@example\.com/)).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: 'Appearance: follow system' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
    await user.click(trigger);
    await user.click(screen.getByRole('menuitem', { name: 'Appearance: follow system' }));
    expect(document.documentElement).toHaveAttribute('data-theme', 'light');
    await user.click(trigger);
    expect(screen.getByRole('menuitem', { name: 'Appearance: light' })).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: 'Sign out' }));
    expect(
      await screen.findByRole('heading', { name: 'Sign in to Example Corp' }),
    ).toBeInTheDocument();
  });

  it('stays signed in and says so when the sign-out request fails', async () => {
    const prepared = createApi();
    prepared.api.signOut = () => Promise.reject(problem(0, 'network_error'));
    const { user } = renderRoute('/users', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Rui Costa · Account menu' }));
    await user.click(screen.getByRole('menuitem', { name: 'Sign out' }));
    expect(
      await screen.findByText(
        /^Sign-out failed, you are still signed in\. The server can't be reached/,
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Users', level: 1 })).toBeInTheDocument();
  });

  it('treats a sign-out answered with 401 as an ended session', async () => {
    const prepared = createApi();
    prepared.api.signOut = () => Promise.reject(problem(401, 'unauthenticated'));
    const { user } = renderRoute('/users', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Rui Costa · Account menu' }));
    await user.click(screen.getByRole('menuitem', { name: 'Sign out' }));
    expect(
      await screen.findByRole('heading', { name: 'Sign in to Example Corp' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Your session has ended. Sign in again to continue.'),
    ).toBeInTheDocument();
  });

  it('switches the language from the account menu and remembers it', async () => {
    const { user } = renderRoute('/users');
    const trigger = await screen.findByRole('button', { name: 'Rui Costa · Account menu' });
    await user.click(trigger);
    await user.click(screen.getByRole('menuitem', { name: 'Language: English' }));
    expect(
      await screen.findByRole('heading', { name: 'Пользователи', level: 1 }),
    ).toBeInTheDocument();
    expect(document.documentElement).toHaveAttribute('lang', 'ru');
    expect(window.localStorage.getItem('hail-console-locale')).toBe('ru');
    expect(screen.getByRole('navigation', { name: 'Основная навигация' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Rui Costa · Меню учётной записи' }));
    await user.click(screen.getByRole('menuitem', { name: 'Язык: русский' }));
    expect(await screen.findByRole('heading', { name: 'Users', level: 1 })).toBeInTheDocument();
    expect(document.documentElement).toHaveAttribute('lang', 'en');
  });

  it('shows a 404 inside the shell for an unknown address', async () => {
    renderRoute('/nowhere');
    expect(await screen.findByText("This page doesn't exist")).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Main navigation' })).toBeInTheDocument();
  });

  it('shows the developer panel in development with the mock API', async () => {
    renderRoute('/users');
    expect(await screen.findByText('Developer panel')).toBeInTheDocument();
  });
});

describe('API selection', () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.resetModules();
  });

  it('defaults to the mock API in development and the HTTP API otherwise', async () => {
    const { resolveApiMode } = await import('./config');
    expect(resolveApiMode(undefined, true)).toBe('mock');
    expect(resolveApiMode(undefined, false)).toBe('http');
    expect(resolveApiMode('http', true)).toBe('http');
    expect(resolveApiMode('mock', false)).toBe('mock');
    expect(() => resolveApiMode('fake', true)).toThrow(/VITE_HAIL_API/);
  });

  it('hides the developer panel when the HTTP API is selected', async () => {
    vi.stubEnv('VITE_HAIL_API', 'http');
    vi.resetModules();
    const config = await import('./config');
    expect(config.apiMode).toBe('http');
    expect(config.devPanelEnabled).toBe(false);
  });

  it('shows it only for the mock API in a dev build', async () => {
    vi.stubEnv('VITE_HAIL_API', 'mock');
    vi.resetModules();
    const config = await import('./config');
    expect(config.devPanelEnabled).toBe(true);
    vi.stubEnv('DEV', false);
    vi.resetModules();
    const production = await import('./config');
    expect(production.devPanelEnabled).toBe(false);
  });
});

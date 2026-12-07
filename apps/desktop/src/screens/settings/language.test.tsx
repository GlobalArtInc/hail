import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import type { AppSnapshot } from '../../backend/types';
import { LOCALE_NAMES, SUPPORTED_LOCALES } from '../../i18n';
import italian from '../../i18n/it.json';
import { setLocalePreference } from '../../i18n/preference';
import { stubBackend } from '../../test/stubBackend';

const RAW_KEY = /\b(app|error|common)\.[a-z][a-z0-9_.]+/;

function show(hash: string, overrides: Partial<AppSnapshot> = {}) {
  window.location.hash = hash;
  const backend = stubBackend(overrides);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

afterEach(() => {
  vi.restoreAllMocks();
  setLocalePreference('system');
  document.documentElement.lang = 'en';
});

describe('language settings', () => {
  it('offers the system default and the twelve languages under their own names', () => {
    show('#/settings/language');
    const group = screen.getByRole('group', { name: 'Interface language' });
    const labels = within(group)
      .getAllByRole('radio')
      .map((radio) => radio.closest('label')?.textContent);
    expect(labels).toEqual([
      'System default',
      ...SUPPORTED_LOCALES.map((locale) => LOCALE_NAMES[locale]),
    ]);
    expect(screen.getByRole('radio', { name: 'System default' })).toBeChecked();
    expect(document.body.textContent).not.toMatch(RAW_KEY);
  });

  it('applies a choice at once and keeps it in the webview storage', async () => {
    const user = userEvent.setup();
    show('#/settings/language');
    await user.click(screen.getByRole('radio', { name: 'Deutsch' }));
    expect(window.localStorage.getItem('hail-desktop-locale')).toBe('de');
    expect(document.documentElement).toHaveAttribute('lang', 'de');
    expect(screen.getByRole('radio', { name: 'Deutsch' })).toBeChecked();
    expect(screen.getByRole('link', { name: 'Konten' })).toBeInTheDocument();
  });

  it('starts from the stored choice and returns to the system language', async () => {
    const user = userEvent.setup();
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['fr-FR']);
    window.localStorage.setItem('hail-desktop-locale', 'ja');
    show('#/settings/language');
    expect(document.documentElement).toHaveAttribute('lang', 'ja');
    expect(screen.getByRole('radio', { name: '日本語' })).toBeChecked();
    await user.click(screen.getAllByRole('radio')[0]!);
    expect(window.localStorage.getItem('hail-desktop-locale')).toBe('system');
    expect(document.documentElement).toHaveAttribute('lang', 'fr');
  });

  it('ignores a stored value that is not a language', () => {
    window.localStorage.setItem('hail-desktop-locale', 'xx');
    show('#/settings/language');
    expect(document.documentElement).toHaveAttribute('lang', 'en');
    expect(screen.getByRole('radio', { name: 'System default' })).toBeChecked();
  });

  it('applies the choice and says so when the storage refuses it', async () => {
    const user = userEvent.setup();
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('quota');
    });
    show('#/settings/language');
    await user.click(screen.getByRole('radio', { name: 'Italiano' }));
    expect(document.documentElement).toHaveAttribute('lang', 'it');
    expect(screen.getByRole('status')).toHaveTextContent(
      italian['app.settings.language.not_saved'],
    );
  });

  it('is reachable before sign-in', () => {
    show('#/settings/language', { session: 'needs-sign-in', accounts: [] });
    expect(screen.getByRole('group', { name: 'Interface language' })).toBeInTheDocument();
  });
});

describe('about', () => {
  it('shows the versions of the app and the core and where the licence texts are', () => {
    show('#/settings/about');
    expect(screen.getByText(/^Version 1\.0\.0 \(core 1\.0\.0\)$/)).toBeInTheDocument();
    expect(screen.getByText(/THIRD_PARTY_LICENSES_DESKTOP\.md/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Export diagnostics…' })).toHaveAttribute(
      'href',
      '#/diagnostics',
    );
    expect(document.body.textContent).not.toMatch(RAW_KEY);
  });

  it('has no update controls, which the core does not have yet', () => {
    show('#/settings/about');
    expect(screen.queryByRole('button', { name: /update|install/i })).not.toBeInTheDocument();
    expect(screen.queryByText(/up to date/i)).not.toBeInTheDocument();
  });
});

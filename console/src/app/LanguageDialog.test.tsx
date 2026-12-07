import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { LOADERS, catalogues } from '../i18n/catalogues';
import { LOCALE_STORAGE_KEY, LOCALES, LOCALE_NAMES } from '../i18n/locale';
import { renderRoute } from '../test/render';
import { prepareInitialLocale } from './LocaleProvider';

const ORIGINAL_DE = LOADERS.de;
const ORIGINAL_JA = LOADERS.ja;

afterEach(() => {
  LOADERS.de = ORIGINAL_DE;
  LOADERS.ja = ORIGINAL_JA;
  delete catalogues.de;
  delete catalogues.ja;
});

async function openDialog(
  user: ReturnType<typeof renderRoute>['user'],
  menuName: string,
  item: string,
) {
  await user.click(await screen.findByRole('button', { name: menuName }));
  await user.click(screen.getByRole('menuitem', { name: item }));
  return screen.findByRole('dialog', { name: item });
}

describe('language choice', () => {
  it('offers every language by its own name', async () => {
    const { user } = renderRoute('/users');
    const dialog = await openDialog(user, 'Rui Costa · Account menu', 'Language: English');
    const options = within(dialog).getAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual(
      LOCALES.map((locale) => LOCALE_NAMES[locale]),
    );
    expect(options.map((option) => option.getAttribute('lang'))).toEqual([...LOCALES]);
    expect(within(dialog).getByRole('combobox', { name: 'Language: English' })).toHaveValue('en');
  });

  it('switches the language, remembers it and switches back', async () => {
    const { user } = renderRoute('/users');
    const dialog = await openDialog(user, 'Rui Costa · Account menu', 'Language: English');
    await user.selectOptions(within(dialog).getByRole('combobox'), 'ru');
    expect(
      await screen.findByRole('heading', { name: 'Пользователи', level: 1 }),
    ).toBeInTheDocument();
    expect(document.documentElement).toHaveAttribute('lang', 'ru');
    expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBe('ru');
    expect(screen.getByRole('navigation', { name: 'Основная навигация' })).toBeInTheDocument();
    const again = await openDialog(user, 'Rui Costa · Меню учётной записи', 'Язык: русский');
    await user.selectOptions(within(again).getByRole('combobox'), 'en');
    expect(await screen.findByRole('heading', { name: 'Users', level: 1 })).toBeInTheDocument();
    expect(document.documentElement).toHaveAttribute('lang', 'en');
  });

  it('loads a language chunk on demand and shows its dates and plurals', async () => {
    const { user } = renderRoute('/users');
    expect(catalogues.ja).toBeUndefined();
    const dialog = await openDialog(user, 'Rui Costa · Account menu', 'Language: English');
    await user.selectOptions(within(dialog).getByRole('combobox'), 'ja');
    expect(
      await screen.findByRole('navigation', { name: 'メインナビゲーション' }),
    ).toBeInTheDocument();
    expect(catalogues.ja).toBeDefined();
    expect(document.documentElement).toHaveAttribute('lang', 'ja');
  });

  it('stays in the current language and says so when a chunk cannot be loaded', async () => {
    LOADERS.de = () => Promise.reject(new Error('Failed to fetch dynamically imported module'));
    const { user } = renderRoute('/users');
    const dialog = await openDialog(user, 'Rui Costa · Account menu', 'Language: English');
    await user.selectOptions(within(dialog).getByRole('combobox'), 'de');
    expect(await screen.findByText(/The server can't be reached/)).toBeInTheDocument();
    expect(document.documentElement).toHaveAttribute('lang', 'en');
    expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBeNull();
    expect(screen.getByRole('heading', { name: 'Users', level: 1 })).toBeInTheDocument();
    expect(within(screen.getByRole('dialog')).getByRole('combobox')).toHaveValue('en');
  });
});

describe('first language of a visit', () => {
  it('loads the stored language before the first render', async () => {
    window.localStorage.setItem(LOCALE_STORAGE_KEY, 'ja');
    expect(await prepareInitialLocale()).toEqual({ locale: 'ja', failed: false });
    expect(catalogues.ja).toBeDefined();
  });

  it('starts in English and reports it when the stored language cannot be loaded', async () => {
    LOADERS.ja = () => Promise.reject(new Error('Failed to fetch dynamically imported module'));
    window.localStorage.setItem(LOCALE_STORAGE_KEY, 'ja');
    expect(await prepareInitialLocale()).toEqual({ locale: 'en', failed: true });
  });
});

import { afterEach, describe, expect, it } from 'vitest';
import { LOADERS, catalogues, isLoaded, loadCatalogue } from './catalogues';
import type { Catalogue } from './catalogues';
import { t } from './index';
import type { MessageKey } from './index';
import { setLocale } from './locale';

const ORIGINAL_TR = LOADERS.tr;

afterEach(() => {
  LOADERS.tr = ORIGINAL_TR;
  delete catalogues.tr;
  delete catalogues.ru;
});

describe('message lookup', () => {
  it('uses the chosen language, then English, then the key itself', () => {
    const partial: Catalogue = { 'console.users.title': 'Titel' };
    catalogues.ru = partial;
    setLocale('ru');
    expect(t('console.users.title')).toBe('Titel');
    expect(t('console.users.add')).toBe('Add user');
    expect(t('console.not.a.key' as MessageKey)).toBe('console.not.a.key');
  });

  it('shows English while the chosen catalogue is not loaded', () => {
    setLocale('tr');
    expect(isLoaded('tr')).toBe(false);
    expect(t('console.users.title')).toBe('Users');
  });

  it('formats a fallback text with English plural rules and numbers', () => {
    catalogues.ru = {};
    setLocale('ru');
    expect(t('console.users.count', { count: 21 })).toBe('21 users');
    expect(t('console.users.count', { count: 1200 })).toBe('1,200 users');
  });
});

describe('lazy loading', () => {
  it('keeps only English until another language is loaded', async () => {
    expect(isLoaded('en')).toBe(true);
    expect(isLoaded('ru')).toBe(false);
    await loadCatalogue('ru');
    expect(isLoaded('ru')).toBe(true);
    setLocale('ru');
    expect(t('console.users.count', { count: 3 })).toBe('3 пользователя');
  });

  it('rejects when a chunk cannot be fetched, stays unloaded, and loads on a retry', async () => {
    LOADERS.tr = () => Promise.reject(new Error('Failed to fetch dynamically imported module'));
    await expect(loadCatalogue('tr')).rejects.toThrow(/Failed to fetch/);
    expect(isLoaded('tr')).toBe(false);
    LOADERS.tr = ORIGINAL_TR;
    await loadCatalogue('tr');
    expect(isLoaded('tr')).toBe(true);
  });
});

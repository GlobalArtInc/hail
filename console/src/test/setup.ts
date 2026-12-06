import '@testing-library/jest-dom/vitest';
import { cleanup, configure } from '@testing-library/react';
import { afterEach } from 'vitest';
import { DEFAULT_LOCALE, setLocale } from '../i18n/locale';

configure({ asyncUtilTimeout: 5000 });

afterEach(() => {
  cleanup();
  setLocale(DEFAULT_LOCALE);
  document.documentElement.lang = DEFAULT_LOCALE;
  window.localStorage.clear();
  window.sessionStorage.clear();
  document.documentElement.removeAttribute('data-theme');
});

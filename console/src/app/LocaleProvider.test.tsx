import { act, render, screen } from '@testing-library/react';
import { useEffect } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ToastProvider } from '../components/Toast';
import { LOADERS, catalogues } from '../i18n/catalogues';
import { LOCALE_STORAGE_KEY } from '../i18n/locale';
import type { Locale } from '../i18n/locale';
import { LocaleProvider, useLocale } from './LocaleProvider';
import type { PreparedLocale } from './LocaleProvider';

const ORIGINAL_DE = LOADERS.de;
const ORIGINAL_JA = LOADERS.ja;
const UNREACHABLE = /The server can't be reached/;

interface Captured {
  choose: ((locale: Locale) => Promise<boolean>) | null;
}

const captured: Captured = { choose: null };

afterEach(() => {
  vi.restoreAllMocks();
  LOADERS.de = ORIGINAL_DE;
  LOADERS.ja = ORIGINAL_JA;
  delete catalogues.de;
  delete catalogues.ja;
  delete catalogues.ru;
  captured.choose = null;
});

function Probe() {
  const { locale, choose } = useLocale();
  useEffect(() => {
    captured.choose = choose;
  }, [choose]);
  return <p data-testid="locale">{locale}</p>;
}

function mount(initial?: PreparedLocale) {
  render(
    <ToastProvider>
      <LocaleProvider initial={initial}>
        <Probe />
      </LocaleProvider>
    </ToastProvider>,
  );
}

function choose(locale: Locale): Promise<boolean> {
  if (captured.choose === null) {
    throw new Error('LocaleProvider is not mounted');
  }
  return captured.choose(locale);
}

type Loader = (typeof LOADERS)['de'];

interface Held {
  loader: Loader;
  release: () => void;
}

function held(original: Loader): Held {
  let open = (): void => undefined;
  const opened = new Promise<void>((resolve) => {
    open = resolve;
  });
  return {
    loader: () => opened.then(original),
    release: () => {
      open();
    },
  };
}

describe('LocaleProvider', () => {
  it('tells the user when the language of the visit could not be loaded', async () => {
    mount({ locale: 'en', failed: true });
    expect(await screen.findByText(UNREACHABLE)).toBeInTheDocument();
    expect(screen.getByTestId('locale')).toHaveTextContent('en');
  });

  it('shows no message when the language of the visit loaded', () => {
    mount({ locale: 'en', failed: false });
    expect(screen.queryByText(UNREACHABLE)).toBeNull();
  });

  it('keeps the latest choice when an earlier one finishes loading last', async () => {
    const german = held(ORIGINAL_DE);
    const japanese = held(ORIGINAL_JA);
    LOADERS.de = german.loader;
    LOADERS.ja = japanese.loader;
    mount();
    const first = choose('de');
    const second = choose('ja');
    await act(async () => {
      japanese.release();
      expect(await second).toBe(true);
    });
    await act(async () => {
      german.release();
      expect(await first).toBe(false);
    });
    expect(screen.getByTestId('locale')).toHaveTextContent('ja');
    expect(document.documentElement).toHaveAttribute('lang', 'ja');
    expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBe('ja');
  });

  it('switches the language even when the browser refuses to store it', async () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('The quota has been exceeded.', 'QuotaExceededError');
    });
    mount();
    await act(async () => {
      expect(await choose('ru')).toBe(true);
    });
    expect(screen.getByTestId('locale')).toHaveTextContent('ru');
    expect(document.documentElement).toHaveAttribute('lang', 'ru');
  });
});

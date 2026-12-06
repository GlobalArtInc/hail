import { Fragment, createContext, useCallback, useContext, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { LOCALE_STORAGE_KEY, detectLocale, setLocale } from '../i18n/locale';
import type { Locale } from '../i18n/locale';

interface LocaleContextValue {
  locale: Locale;
  choose: (locale: Locale) => void;
}

const LocaleContext = createContext<LocaleContextValue | null>(null);

function readStored(): string | null {
  try {
    return window.localStorage.getItem(LOCALE_STORAGE_KEY);
  } catch {
    return null;
  }
}

function activate(locale: Locale): void {
  setLocale(locale);
  document.documentElement.lang = locale;
}

export function initialLocale(): Locale {
  return detectLocale(readStored(), window.navigator.languages);
}

export interface LocaleProviderProps {
  children: ReactNode;
}

export function LocaleProvider({ children }: LocaleProviderProps) {
  const [locale, setChosen] = useState<Locale>(() => {
    const initial = initialLocale();
    activate(initial);
    return initial;
  });

  const choose = useCallback((next: Locale) => {
    activate(next);
    try {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, next);
    } finally {
      setChosen(next);
    }
  }, []);

  const value = useMemo(() => ({ locale, choose }), [locale, choose]);
  return (
    <LocaleContext.Provider value={value}>
      <Fragment key={locale}>{children}</Fragment>
    </LocaleContext.Provider>
  );
}

export function useLocale(): LocaleContextValue {
  const value = useContext(LocaleContext);
  if (value === null) {
    throw new Error('LocaleProvider is missing');
  }
  return value;
}

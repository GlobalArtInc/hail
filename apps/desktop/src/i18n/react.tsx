import { createContext, useContext, useEffect, useMemo, useSyncExternalStore } from 'react';
import type { ReactNode } from 'react';
import { createTranslate, resolveLocale } from './index';
import type { Locale, LocalePreference, Translate } from './index';
import { getLocalePreference, subscribeLocalePreference } from './preference';

interface I18nValue {
  readonly locale: Locale;
  readonly t: Translate;
}

interface I18nProviderProps {
  readonly preference: LocalePreference;
  readonly children: ReactNode;
}

const I18nContext = createContext<I18nValue | null>(null);

export function I18nProvider({ preference, children }: I18nProviderProps) {
  const value = useMemo<I18nValue>(() => {
    const locale = resolveLocale(preference, navigator.languages);
    return { locale, t: createTranslate(locale) };
  }, [preference]);
  useEffect(() => {
    document.documentElement.lang = value.locale;
  }, [value.locale]);
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

function useI18n(): I18nValue {
  const value = useContext(I18nContext);
  if (value === null) {
    throw new Error('I18nProvider is missing');
  }
  return value;
}

export function useT(): Translate {
  return useI18n().t;
}

export function useLocale(): Locale {
  return useI18n().locale;
}

export function useLocalePreference(): LocalePreference {
  return useSyncExternalStore(subscribeLocalePreference, getLocalePreference);
}

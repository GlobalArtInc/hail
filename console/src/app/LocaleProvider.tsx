import {
  Fragment,
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import type { ReactNode } from 'react';
import { useToast } from '../components/Toast';
import { isLoaded, loadCatalogue, t } from '../i18n';
import { DEFAULT_LOCALE, LOCALE_STORAGE_KEY, detectLocale, setLocale } from '../i18n/locale';
import type { Locale } from '../i18n/locale';

interface LocaleContextValue {
  locale: Locale;
  choose: (locale: Locale) => Promise<boolean>;
}

const LocaleContext = createContext<LocaleContextValue | null>(null);

function readStored(): string | null {
  try {
    return window.localStorage.getItem(LOCALE_STORAGE_KEY);
  } catch {
    return null;
  }
}

function writeStored(locale: Locale): void {
  try {
    window.localStorage.setItem(LOCALE_STORAGE_KEY, locale);
  } catch {
    return;
  }
}

function activate(locale: Locale): void {
  setLocale(locale);
  document.documentElement.lang = locale;
}

export function initialLocale(): Locale {
  return detectLocale(readStored(), window.navigator.languages);
}

export interface PreparedLocale {
  locale: Locale;
  failed: boolean;
}

export async function prepareInitialLocale(): Promise<PreparedLocale> {
  const wanted = initialLocale();
  try {
    await loadCatalogue(wanted);
    return { locale: wanted, failed: false };
  } catch {
    return { locale: DEFAULT_LOCALE, failed: true };
  }
}

export interface LocaleProviderProps {
  children: ReactNode;
  initial?: PreparedLocale | undefined;
}

export function LocaleProvider({ children, initial }: LocaleProviderProps) {
  const toast = useToast();
  const latest = useRef(0);
  const [locale, setChosen] = useState<Locale>(() => {
    const wanted = initial?.locale ?? initialLocale();
    const start = isLoaded(wanted) ? wanted : DEFAULT_LOCALE;
    activate(start);
    return start;
  });

  const startFailed = initial?.failed === true;
  useEffect(() => {
    if (startFailed) {
      toast.show(t('console.common.network_error'));
    }
  }, [startFailed, toast]);

  const choose = useCallback(
    async (next: Locale): Promise<boolean> => {
      latest.current += 1;
      const request = latest.current;
      try {
        await loadCatalogue(next);
      } catch {
        if (request === latest.current) {
          toast.show(t('console.common.network_error'));
        }
        return false;
      }
      if (request !== latest.current) {
        return false;
      }
      activate(next);
      writeStored(next);
      setChosen(next);
      return true;
    },
    [toast],
  );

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

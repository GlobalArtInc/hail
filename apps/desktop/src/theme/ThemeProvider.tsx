import { createContext, useCallback, useContext, useLayoutEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import type { ThemePreference } from '../backend/types';

const STORAGE_KEY = 'hail.theme';
const PREFERENCES: readonly ThemePreference[] = ['system', 'light', 'dark'];

interface ThemeValue {
  readonly preference: ThemePreference;
  setPreference(next: ThemePreference): void;
}

interface ThemeProviderProps {
  readonly children: ReactNode;
}

const ThemeContext = createContext<ThemeValue | null>(null);

export function readStoredTheme(): ThemePreference {
  const stored = window.localStorage.getItem(STORAGE_KEY);
  return PREFERENCES.find((preference) => preference === stored) ?? 'system';
}

export function storeTheme(preference: ThemePreference): void {
  window.localStorage.setItem(STORAGE_KEY, preference);
}

export function applyTheme(preference: ThemePreference): void {
  const root = document.documentElement;
  if (preference === 'system') {
    root.removeAttribute('data-theme');
  } else {
    root.setAttribute('data-theme', preference);
  }
}

export function ThemeProvider({ children }: ThemeProviderProps) {
  const [preference, setPreferenceState] = useState<ThemePreference>(readStoredTheme);

  useLayoutEffect(() => {
    applyTheme(preference);
  }, [preference]);

  const setPreference = useCallback((next: ThemePreference) => {
    storeTheme(next);
    setPreferenceState(next);
  }, []);

  const value = useMemo<ThemeValue>(
    () => ({ preference, setPreference }),
    [preference, setPreference],
  );
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeValue {
  const value = useContext(ThemeContext);
  if (value === null) {
    throw new Error('ThemeProvider is missing');
  }
  return value;
}

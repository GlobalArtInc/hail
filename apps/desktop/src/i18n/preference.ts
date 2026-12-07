import { SUPPORTED_LOCALES } from './catalogs';
import type { LocalePreference } from './index';

export const LOCALE_STORAGE_KEY = 'hail-desktop-locale';

type Listener = () => void;

const listeners = new Set<Listener>();
let unsaved: LocalePreference | null = null;

function parse(value: string | null): LocalePreference {
  return SUPPORTED_LOCALES.find((locale) => locale === value) ?? 'system';
}

function readStored(): LocalePreference {
  try {
    return parse(window.localStorage.getItem(LOCALE_STORAGE_KEY));
  } catch {
    return 'system';
  }
}

export function getLocalePreference(): LocalePreference {
  return unsaved ?? readStored();
}

export function setLocalePreference(preference: LocalePreference): boolean {
  let stored = true;
  try {
    window.localStorage.setItem(LOCALE_STORAGE_KEY, preference);
  } catch {
    stored = false;
  }
  unsaved = stored ? null : preference;
  for (const listener of listeners) {
    listener();
  }
  return stored;
}

export function subscribeLocalePreference(listener: Listener): () => void {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => {
    if (event.key === LOCALE_STORAGE_KEY || event.key === null) {
      listener();
    }
  };
  window.addEventListener('storage', onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener('storage', onStorage);
  };
}

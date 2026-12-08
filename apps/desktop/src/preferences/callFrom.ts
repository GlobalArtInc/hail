export const CALL_FROM_STORAGE_KEY = 'hail-desktop-call-from';

type Listener = () => void;

const listeners = new Set<Listener>();
let unsaved: string | null = null;

export function getPreferredAccountId(): string | null {
  if (unsaved !== null) {
    return unsaved;
  }
  try {
    const stored = window.localStorage.getItem(CALL_FROM_STORAGE_KEY);
    return stored === null || stored === '' ? null : stored;
  } catch {
    return null;
  }
}

export function setPreferredAccountId(accountId: string): boolean {
  let stored = true;
  try {
    window.localStorage.setItem(CALL_FROM_STORAGE_KEY, accountId);
  } catch {
    stored = false;
  }
  unsaved = stored ? null : accountId;
  for (const listener of listeners) {
    listener();
  }
  return stored;
}

export function subscribePreferredAccount(listener: Listener): () => void {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => {
    if (event.key === CALL_FROM_STORAGE_KEY || event.key === null) {
      listener();
    }
  };
  window.addEventListener('storage', onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener('storage', onStorage);
  };
}

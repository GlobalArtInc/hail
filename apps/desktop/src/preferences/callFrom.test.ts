import { describe, expect, it, vi } from 'vitest';
import {
  CALL_FROM_STORAGE_KEY,
  getPreferredAccountId,
  setPreferredAccountId,
  subscribePreferredAccount,
} from './callFrom';

describe('call from preference', () => {
  it('is empty until an account is chosen', () => {
    expect(getPreferredAccountId()).toBeNull();
  });

  it('is saved, read back and announced to listeners', () => {
    const listener = vi.fn();
    const unsubscribe = subscribePreferredAccount(listener);
    expect(setPreferredAccountId('acc-1')).toBe(true);
    expect(getPreferredAccountId()).toBe('acc-1');
    expect(window.localStorage.getItem(CALL_FROM_STORAGE_KEY)).toBe('acc-1');
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
    setPreferredAccountId('acc-2');
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it('survives a new session', async () => {
    setPreferredAccountId('acc-1');
    vi.resetModules();
    const fresh = await import('./callFrom');
    expect(fresh.getPreferredAccountId()).toBe('acc-1');
  });

  it('follows a change made in another window', () => {
    const listener = vi.fn();
    const unsubscribe = subscribePreferredAccount(listener);
    window.localStorage.setItem(CALL_FROM_STORAGE_KEY, 'acc-3');
    window.dispatchEvent(new StorageEvent('storage', { key: CALL_FROM_STORAGE_KEY }));
    window.dispatchEvent(new StorageEvent('storage', { key: 'other' }));
    expect(listener).toHaveBeenCalledTimes(1);
    expect(getPreferredAccountId()).toBe('acc-3');
    unsubscribe();
  });

  it('stays in effect for the session when the storage is unavailable', () => {
    const refuse = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('denied');
    });
    const unreadable = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('denied');
    });
    expect(getPreferredAccountId()).toBeNull();
    expect(setPreferredAccountId('acc-4')).toBe(false);
    expect(getPreferredAccountId()).toBe('acc-4');
    refuse.mockRestore();
    unreadable.mockRestore();
    expect(setPreferredAccountId('acc-5')).toBe(true);
    expect(getPreferredAccountId()).toBe('acc-5');
  });
});

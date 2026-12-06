import { beforeEach, describe, expect, it, vi } from 'vitest';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));

import { hideIncomingWindow, setTrayState, showIncomingWindow, takeDialPrefill } from './native';

describe('native shell commands', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
  });

  it('sends the tray state by name', async () => {
    bridge.invoke.mockResolvedValue(null);
    await expect(setTrayState('offline')).resolves.toEqual({ ok: true });
    expect(bridge.invoke).toHaveBeenCalledWith('tray_set_state', { state: 'offline' });
  });

  it('passes typed error codes through', async () => {
    bridge.invoke.mockRejectedValue('invalid_argument');
    await expect(setTrayState('update')).resolves.toEqual({ ok: false, code: 'invalid_argument' });
  });

  it('reports anything else as a plain failure', async () => {
    bridge.invoke.mockRejectedValue('Command window_show_incoming not allowed by ACL');
    await expect(showIncomingWindow()).resolves.toEqual({ ok: false, code: 'failed' });
  });

  it('shows and hides the incoming-call panel', async () => {
    bridge.invoke.mockResolvedValue(null);
    await showIncomingWindow();
    await hideIncomingWindow();
    expect(bridge.invoke.mock.calls.map(([command]) => command)).toEqual([
      'window_show_incoming',
      'window_hide_incoming',
    ]);
  });
});

describe('dial link prefill', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
  });

  it('takes the pending link without touching anything else', async () => {
    const prefill = { kind: 'number', target: '+15550100', display: '+15550100' };
    bridge.invoke.mockResolvedValueOnce(prefill).mockResolvedValueOnce(null);
    await expect(takeDialPrefill()).resolves.toEqual({ ok: true, prefill });
    await expect(takeDialPrefill()).resolves.toEqual({ ok: true, prefill: null });
    expect(bridge.invoke.mock.calls).toEqual([['dialer_take_prefill'], ['dialer_take_prefill']]);
  });

  it('refuses a malformed payload', async () => {
    for (const payload of [
      { kind: 'call', target: '+1', display: '+1' },
      { kind: 'sip', target: 'sip:a@b\r\nRoute: x', display: 'a@b' },
      { kind: 'number', target: '', display: '' },
      { kind: 'number', target: '1'.repeat(513), display: '1' },
      'tel:+1',
    ]) {
      bridge.invoke.mockResolvedValueOnce(payload);
      await expect(takeDialPrefill()).resolves.toEqual({ ok: false, code: 'failed' });
    }
  });

  it('passes typed error codes through', async () => {
    bridge.invoke.mockRejectedValue('forbidden');
    await expect(takeDialPrefill()).resolves.toEqual({ ok: false, code: 'forbidden' });
  });
});

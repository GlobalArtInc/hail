import { beforeEach, describe, expect, it, vi } from 'vitest';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));

import { hideIncomingWindow, setTrayState, showIncomingWindow } from './native';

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

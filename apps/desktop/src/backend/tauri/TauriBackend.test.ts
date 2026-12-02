import { beforeEach, describe, expect, it, vi } from 'vitest';

interface BridgeEvent {
  readonly payload: unknown;
}

type EventHandler = (event: BridgeEvent) => void;

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string) => Promise<unknown>>(),
  handler: null as EventHandler | null,
  unlisten: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (_name: string, handler: EventHandler) => {
    bridge.handler = handler;
    return Promise.resolve(bridge.unlisten);
  },
}));

import { TauriBackend } from './TauriBackend';

describe('TauriBackend', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.unlisten.mockReset();
    bridge.handler = null;
  });

  it('starts the core and reports it running', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend();
    await backend.start();
    expect(bridge.invoke).toHaveBeenCalledWith('core_start');
    expect(backend.getSnapshot().core).toEqual({ status: 'running', dataDirReady: true });
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('surfaces a failed start instead of swallowing it', async () => {
    bridge.invoke.mockRejectedValue(new Error('no data dir'));
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().core.status).toBe('failed');
    expect(backend.getSnapshot().error).toEqual({ code: 'core-failed', detail: 'no data dir' });
  });

  it('refreshes the status when the core reports skipped events', async () => {
    bridge.invoke.mockResolvedValueOnce({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend();
    await backend.start();
    bridge.invoke.mockResolvedValueOnce({ status: 'running', dataDirReady: true });
    bridge.handler?.({ payload: { kind: 'events_skipped', count: 4 } });
    await vi.waitFor(() => {
      expect(bridge.invoke).toHaveBeenCalledWith('core_status');
    });
  });

  it('flags malformed core events', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend();
    await backend.start();
    bridge.handler?.({ payload: { kind: 'nonsense' } });
    expect(backend.getSnapshot().error?.code).toBe('core-event-invalid');
  });

  it('reports unavailable actions visibly and stops listening on stop', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend();
    await backend.start();
    backend.actions.clearHistory();
    expect(backend.getSnapshot().error).toEqual({ code: 'not-available', detail: 'clearHistory' });
    backend.actions.dismissError();
    expect(backend.getSnapshot().error).toBeNull();
    await backend.stop();
    expect(bridge.unlisten).toHaveBeenCalledOnce();
  });
});

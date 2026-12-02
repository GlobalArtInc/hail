import { beforeEach, describe, expect, it, vi } from 'vitest';

interface BridgeEvent {
  readonly payload: unknown;
}

type EventHandler = (event: BridgeEvent) => void;

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string) => Promise<unknown>>(),
  handler: null as EventHandler | null,
  unlisten: vi.fn(),
  label: 'main',
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (_name: string, handler: EventHandler) => {
    bridge.handler = handler;
    return Promise.resolve(bridge.unlisten);
  },
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: bridge.label }),
}));

import { TauriBackend } from './TauriBackend';

describe('TauriBackend', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.unlisten.mockReset();
    bridge.handler = null;
    bridge.label = 'main';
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

  it('reports typed command error codes as the failure detail', async () => {
    bridge.invoke.mockRejectedValue('stopping');
    const backend = new TauriBackend();
    await backend.start();
    expect(backend.getSnapshot().error).toEqual({ code: 'core-failed', detail: 'stopping' });
  });

  it('refreshes the status on core events it does not know yet', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend();
    await backend.start();
    bridge.invoke.mockClear();
    bridge.handler?.({ payload: { kind: 'unknown' } });
    await vi.waitFor(() => {
      expect(bridge.invoke).toHaveBeenCalledWith('core_status');
    });
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('does not start the core from the incoming-call window', async () => {
    bridge.label = 'incoming';
    const backend = new TauriBackend();
    await backend.start();
    expect(bridge.invoke).not.toHaveBeenCalled();
    expect(bridge.handler).toBeNull();
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('ignores a core start that settles after stop', async () => {
    let settle: (value: unknown) => void = () => undefined;
    bridge.invoke.mockReturnValue(
      new Promise((resolve) => {
        settle = resolve;
      }),
    );
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await vi.waitFor(() => {
      expect(bridge.invoke).toHaveBeenCalledWith('core_start');
    });
    await backend.stop();
    settle({ status: 'running', dataDirReady: true });
    await starting;
    expect(backend.getSnapshot().core.status).toBe('starting');
  });

  it('ignores a core start failure that arrives after stop', async () => {
    let fail: (reason: unknown) => void = () => undefined;
    bridge.invoke.mockReturnValue(
      new Promise((_resolve, reject) => {
        fail = reject;
      }),
    );
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await vi.waitFor(() => {
      expect(bridge.invoke).toHaveBeenCalledWith('core_start');
    });
    await backend.stop();
    fail('failed');
    await starting;
    expect(backend.getSnapshot().core.status).toBe('starting');
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('drops a listener that arrives after stop', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await backend.stop();
    await starting;
    expect(bridge.unlisten).toHaveBeenCalledOnce();
    expect(bridge.invoke).not.toHaveBeenCalled();
  });
});

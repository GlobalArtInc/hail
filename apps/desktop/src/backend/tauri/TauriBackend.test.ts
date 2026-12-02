import { beforeEach, describe, expect, it, vi } from 'vitest';

interface BridgeEvent {
  readonly payload: unknown;
}

type EventHandler = (event: BridgeEvent) => void;
type UnlistenFn = () => void;

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string) => Promise<unknown>>(),
  listen: vi.fn<(handler: EventHandler) => Promise<UnlistenFn>>(),
  handler: null as EventHandler | null,
  unlisten: vi.fn(),
  label: 'main',
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: bridge.invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (_name: string, handler: EventHandler) => bridge.listen(handler),
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: bridge.label }),
}));

import { MockBackend } from '../mock/MockBackend';
import { TauriBackend } from './TauriBackend';
import { parseCoreEvent, parseCoreStatus } from './contract';

describe('TauriBackend', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
    bridge.unlisten.mockReset();
    bridge.listen.mockReset();
    bridge.listen.mockImplementation((handler) => {
      bridge.handler = handler;
      return Promise.resolve(bridge.unlisten);
    });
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

  it('does not subscribe when stopped before the start gets going', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await backend.stop();
    await starting;
    expect(bridge.listen).not.toHaveBeenCalled();
    expect(bridge.invoke).not.toHaveBeenCalled();
  });

  it('unsubscribes a listener that is still registering when the backend stops', async () => {
    let ready: (unlisten: UnlistenFn) => void = () => undefined;
    bridge.listen.mockImplementation(
      () =>
        new Promise<UnlistenFn>((resolve) => {
          ready = resolve;
        }),
    );
    const backend = new TauriBackend('main');
    const starting = backend.start();
    await vi.waitFor(() => {
      expect(bridge.listen).toHaveBeenCalledOnce();
    });
    const stopping = backend.stop();
    expect(bridge.unlisten).not.toHaveBeenCalled();
    ready(bridge.unlisten);
    await stopping;
    await starting;
    expect(bridge.unlisten).toHaveBeenCalledOnce();
    expect(bridge.invoke).not.toHaveBeenCalled();
  });

  it('releases the previous subscription when started again without a stop', async () => {
    const first = vi.fn();
    const second = vi.fn();
    const handlers: EventHandler[] = [];
    const unlistens = [first, second];
    bridge.listen.mockImplementation((handler) => {
      handlers.push(handler);
      return Promise.resolve(unlistens[handlers.length - 1] ?? bridge.unlisten);
    });
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend('main');
    await backend.start();
    await backend.start();
    expect(first).toHaveBeenCalledOnce();
    expect(second).not.toHaveBeenCalled();
    handlers[0]?.({ payload: { kind: 'nonsense' } });
    expect(backend.getSnapshot().error).toBeNull();
    handlers[1]?.({ payload: { kind: 'nonsense' } });
    expect(backend.getSnapshot().error?.code).toBe('core-event-invalid');
  });

  it('ignores events delivered after the backend stopped', async () => {
    bridge.invoke.mockResolvedValue({ status: 'running', dataDirReady: true });
    const backend = new TauriBackend('main');
    await backend.start();
    await backend.stop();
    bridge.handler?.({ payload: { kind: 'nonsense' } });
    expect(backend.getSnapshot().error).toBeNull();
  });
});

describe('Tauri contract', () => {
  it('exposes every mock action so the real backend never silently lacks one', () => {
    const mockActions = Object.keys(new MockBackend('ready').actions).sort();
    const tauriActions = Object.keys(new TauriBackend('main').actions).sort();
    expect(tauriActions).toEqual(mockActions);
  });

  it('parses core events and statuses and rejects malformed payloads', () => {
    expect(parseCoreEvent({ kind: 'started' })).toEqual({ kind: 'started' });
    expect(parseCoreEvent({ kind: 'settings_changed', key: 'language' })).toEqual({
      kind: 'settings_changed',
      key: 'language',
    });
    expect(parseCoreEvent({ kind: 'events_skipped', count: 3 })).toEqual({
      kind: 'events_skipped',
      count: 3,
    });
    expect(parseCoreEvent({ kind: 'events_skipped' })).toBeNull();
    expect(parseCoreEvent('started')).toBeNull();
    expect(parseCoreStatus({ status: 'running', dataDirReady: true })).toEqual({
      status: 'running',
      dataDirReady: true,
    });
    expect(parseCoreStatus({ status: 'weird', dataDirReady: true })).toBeNull();
    expect(parseCoreStatus({ status: 'running', dataDirReady: 'yes' })).toBeNull();
  });
});

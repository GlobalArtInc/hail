import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: bridge.invoke,
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: 'main' }),
}));

import { emptySnapshot } from '../snapshot';
import type { WireState } from './contract';
import { applyWire } from './state';
import { TauriBackend } from './TauriBackend';
import { parseStreamMessage } from './wire';

const FIXTURES = join(import.meta.dirname, '../../../../../crates/hail-client/tests/fixtures/wire');
const SAVED = {
  fileName: 'hail-diagnostics-20261207-101500.tar',
  bytes: 48640,
  logsTruncated: true,
};

type Json = Record<string, unknown>;

function fixture(name: string): Json {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8')) as Json;
}

function firstRun(): WireState {
  const message = parseStreamMessage(fixture('snapshot-first-run'));
  if (message?.type !== 'snapshot') {
    throw new Error('the first-run fixture is not a snapshot');
  }
  return message.state;
}

async function exported(): Promise<TauriBackend> {
  const backend = new TauriBackend('main');
  backend.actions.exportDiagnostics();
  await vi.waitFor(() => {
    expect(backend.getSnapshot().diagnostics.exportStatus).not.toBe('running');
  });
  return backend;
}

describe('diagnostics over the Tauri bridge', () => {
  beforeEach(() => {
    bridge.invoke.mockReset();
  });

  it('exports without arguments and keeps the file name, size and truncation', async () => {
    bridge.invoke.mockResolvedValue(SAVED);
    const backend = await exported();

    expect(bridge.invoke.mock.calls).toEqual([['diagnostics_export']]);
    expect(backend.getSnapshot().diagnostics).toMatchObject({
      exportStatus: 'saved',
      lastExport: SAVED,
    });
    expect(backend.getSnapshot().error).toBeNull();
  });

  it.each([
    ['cancelled', 'idle'],
    ['busy', 'idle'],
    ['already_exists', 'already-exists'],
    ['failed', 'failed'],
    ['unavailable', 'failed'],
  ])('maps the %s refusal to the %s status without a saved file', async (code, status) => {
    bridge.invoke.mockRejectedValue(code);
    const backend = await exported();

    expect(backend.getSnapshot().diagnostics).toMatchObject({
      exportStatus: status,
      lastExport: null,
    });
    expect(backend.getSnapshot().error).toBeNull();
  });

  it('forgets the previous saved file when a new export starts', async () => {
    bridge.invoke.mockResolvedValueOnce(SAVED);
    const backend = await exported();
    bridge.invoke.mockRejectedValueOnce('already_exists');

    backend.actions.exportDiagnostics();
    expect(backend.getSnapshot().diagnostics).toMatchObject({
      exportStatus: 'running',
      lastExport: null,
    });
    await vi.waitFor(() => {
      expect(backend.getSnapshot().diagnostics.exportStatus).toBe('already-exists');
    });

    expect(backend.getSnapshot().diagnostics.lastExport).toBeNull();
  });

  it('refuses an answer that carries more than the summary', async () => {
    bridge.invoke.mockResolvedValue({ ...SAVED, path: '/Users/someone/Desktop/hail.tar' });
    const backend = await exported();

    expect(backend.getSnapshot().diagnostics).toMatchObject({
      exportStatus: 'failed',
      lastExport: null,
    });
  });

  it('does not start a second export while one is running', () => {
    bridge.invoke.mockImplementation(() => new Promise(() => undefined));
    const backend = new TauriBackend('main');

    backend.actions.exportDiagnostics();
    backend.actions.exportDiagnostics();

    expect(bridge.invoke).toHaveBeenCalledTimes(1);
    expect(backend.getSnapshot().diagnostics.exportStatus).toBe('running');
  });

  it('shows reported call figures and keeps the rest as not reported', () => {
    const slice = parseStreamMessage(fixture('slice-diagnostics'));
    const stats = slice?.type === 'slice' ? slice.patch.diagnostics?.stats : undefined;
    expect(stats).toBeDefined();
    const wire = { ...firstRun(), diagnostics: { ...firstRun().diagnostics, stats: stats ?? {} } };

    const reported = applyWire(emptySnapshot(), wire, 0).diagnostics.reported;

    expect(reported['7']).toEqual({
      codec: 'opus',
      packetsSent: null,
      packetsReceived: null,
      packetsLost: 3,
      lossPercent: null,
      jitterMs: 4.5,
      rttMs: null,
      mos: 4.25,
      path: 'relay',
      signalling: 'tls',
      mediaEncryption: 'sdes-srtp',
      localAddress: null,
      remoteAddress: null,
    });
    expect(Object.values(reported['8'] ?? { missing: true }).every((value) => value === null)).toBe(
      true,
    );
    expect(applyWire(emptySnapshot(), firstRun(), 0).diagnostics.reported).toEqual({});
  });

  it('drops a stats message whose figures are not numbers or null', () => {
    const slice = fixture('slice-diagnostics');
    const value = slice.value as Json;
    const stats = value.stats as Json;
    const broken = {
      ...slice,
      value: { ...value, stats: { ...stats, 7: { ...(stats['7'] as Json), jitterMs: '4.5' } } },
    };

    expect(parseStreamMessage(broken)).toBeNull();
  });
});

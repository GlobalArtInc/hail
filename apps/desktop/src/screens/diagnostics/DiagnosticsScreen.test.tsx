import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import { MockBackend } from '../../backend/mock/MockBackend';
import {
  MARCUS,
  SALES_LINE,
  SALES_LINE_ID,
  baseSnapshot,
  makeCall,
} from '../../backend/mock/fixtures';
import type {
  AppSnapshot,
  DiagnosticsExport,
  DiagnosticsState,
  DirectorySearchResult,
  HailBackend,
  HistoryPageResult,
  ReportedCallStats,
  SnapshotListener,
} from '../../backend/types';

const CALL_ID = 'call-marcus';
const SAVED: DiagnosticsExport = {
  fileName: 'hail-diagnostics-20261207-101500.tar',
  bytes: 123456,
  logsTruncated: false,
};
const NOTHING: ReportedCallStats = {
  codec: null,
  packetsSent: null,
  packetsReceived: null,
  packetsLost: null,
  lossPercent: null,
  jitterMs: null,
  rttMs: null,
  mos: null,
  path: null,
  signalling: null,
  mediaEncryption: null,
  localAddress: null,
  remoteAddress: null,
};
const EVERYTHING: ReportedCallStats = {
  codec: 'PCMA',
  packetsSent: 12000,
  packetsReceived: 11990,
  packetsLost: 10,
  lossPercent: 4.2,
  jitterMs: 12,
  rttMs: 88,
  mos: 3.1,
  path: 'relay',
  signalling: 'tls',
  mediaEncryption: 'dtls-srtp',
  localAddress: '192.0.2.9:40000',
  remoteAddress: '198.51.100.4:30000',
};

class FakeBackend implements HailBackend {
  readonly kind = 'tauri';
  readonly dev = null;
  readonly actions = new MockBackend('ready').actions;
  readonly exported = vi.fn<() => void>();
  private snapshot: AppSnapshot;
  private readonly listeners = new Set<SnapshotListener>();

  constructor(snapshot: AppSnapshot) {
    this.snapshot = snapshot;
    this.actions.exportDiagnostics = this.exported;
  }

  getSnapshot = (): AppSnapshot => this.snapshot;

  subscribe = (listener: SnapshotListener): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  start = (): Promise<void> => Promise.resolve();
  stop = (): Promise<void> => Promise.resolve();
  historyPage = (): Promise<HistoryPageResult> =>
    Promise.resolve({ entries: [], nextCursor: null });
  deleteHistoryEntry = (): Promise<void> => Promise.resolve();
  searchDirectory = (): Promise<DirectorySearchResult> => Promise.resolve({ status: 'superseded' });
  avatarUrl = (): string | null => null;

  set(patch: Partial<AppSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...patch };
    act(() => {
      for (const listener of this.listeners) {
        listener();
      }
    });
  }

  setDiagnostics(patch: Partial<DiagnosticsState>): void {
    this.set({ diagnostics: { ...this.snapshot.diagnostics, ...patch } });
  }
}

function stageOne(patch: Partial<AppSnapshot> = {}, diagnostics: Partial<DiagnosticsState> = {}) {
  const base = baseSnapshot();
  return {
    ...base,
    update: { ...base.update, currentVersion: '2.4.1', coreVersion: '2.4.0' },
    diagnostics: {
      ...base.diagnostics,
      localAddress: '',
      publicAddress: '',
      registrations: [],
      ...diagnostics,
    },
    ...patch,
  };
}

function talking(): Pick<AppSnapshot, 'calls' | 'focusedCallId'> {
  return {
    calls: [makeCall(CALL_ID, MARCUS, SALES_LINE_ID, { elapsedSeconds: 65 })],
    focusedCallId: CALL_ID,
  };
}

function open(snapshot: AppSnapshot): FakeBackend {
  const backend = new FakeBackend(snapshot);
  window.location.hash = '#/diagnostics';
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

function enclosing(element: HTMLElement, selector: string): HTMLElement {
  const found = element.closest<HTMLElement>(selector);
  if (found === null) {
    throw new Error(`no ${selector} around the element`);
  }
  return found;
}

function exportButton(): HTMLElement {
  return screen.getByRole('button', { name: /^(Export…|Exporting…)$/ });
}

describe('summary of what the core reports', () => {
  it('says not reported for every empty field and draws no trace switch', () => {
    open(stageOne());
    expect(screen.getByRole('heading', { name: 'Registrations' }).parentElement).toHaveTextContent(
      'Not reported',
    );
    const network = enclosing(screen.getByRole('heading', { name: 'Network' }), 'section');
    expect(within(network).getAllByText('Not reported')).toHaveLength(2);
    expect(screen.getByText('No call in progress')).toBeInTheDocument();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
    expect(screen.queryByText(/SIP messages/)).not.toBeInTheDocument();
  });

  it('shows the app and core versions from the shell and hides each row when there is none', () => {
    const backend = open(stageOne());
    expect(screen.getByText('2.4.1')).toBeInTheDocument();
    expect(screen.getByText('2.4.0')).toBeInTheDocument();
    backend.set({ update: { ...backend.getSnapshot().update, currentVersion: '' } });
    expect(screen.queryByText('Version')).not.toBeInTheDocument();
    expect(screen.getByText('2.4.0')).toBeInTheDocument();
    backend.set({ update: { ...backend.getSnapshot().update, coreVersion: '' } });
    expect(screen.queryByText('Core')).not.toBeInTheDocument();
    expect(screen.queryByText('This app')).not.toBeInTheDocument();
  });

  it('shows what the core reports in the network and registration cards', () => {
    open(
      stageOne(
        {},
        {
          localAddress: '192.0.2.24',
          publicAddress: '203.0.113.50',
          registrations: [
            { accountId: 'a', label: 'Sales line', renewsInMinutes: 9, registered: true },
            { accountId: 'b', label: 'Lab line', renewsInMinutes: 0, registered: false },
          ],
        },
      ),
    );
    expect(screen.getByText('192.0.2.24')).toBeInTheDocument();
    expect(screen.getByText('203.0.113.50')).toBeInTheDocument();
    expect(screen.getByText('Registered over TLS, renews in 9 min')).toBeInTheDocument();
    expect(screen.getByText('Lab line').nextElementSibling).toHaveTextContent(
      /^Registration failed$/,
    );
    expect(screen.queryByText('Not reported')).not.toBeInTheDocument();
  });

  it('lists a failed account once with the reply of the server', () => {
    const failed = {
      ...SALES_LINE,
      status: 'failed' as const,
      registrationFailure: {
        reason: 'forbidden' as const,
        status: 403,
        text: '403 Forbidden',
      },
    };
    open(
      stageOne(
        { accounts: [failed] },
        {
          registrations: [
            {
              accountId: SALES_LINE_ID,
              label: 'Sales line',
              renewsInMinutes: 0,
              registered: false,
            },
            { accountId: 'b', label: 'Lab line', renewsInMinutes: 9, registered: true },
          ],
        },
      ),
    );
    expect(screen.getAllByText('Sales line')).toHaveLength(1);
    expect(screen.getByText('Sales line').nextElementSibling).toHaveTextContent(
      /^Refused by the PBX \(403 Forbidden\)$/,
    );
    expect(screen.getByText('Lab line')).toBeInTheDocument();
  });
});

describe('call figures', () => {
  it('says not reported for each figure the engine left empty and never shows zero for them', () => {
    open(stageOne(talking(), { reported: { [CALL_ID]: NOTHING } }));
    expect(screen.getByRole('heading', { name: 'Call with Marcus Chen' })).toBeInTheDocument();
    const metrics = enclosing(screen.getByText('Packet loss'), '.metrics');
    expect(within(metrics).getAllByText('Not reported')).toHaveLength(6);
    const connection = enclosing(screen.getByRole('heading', { name: 'Connection' }), 'section');
    expect(within(connection).getAllByText('Not reported')).toHaveLength(7);
    expect(screen.queryByText(/^0([.,]0)?\s?(%|ms)?$/)).not.toBeInTheDocument();
    expect(screen.queryByText('Audio may break up')).not.toBeInTheDocument();
  });

  it('explains that nothing arrived when the engine has no entry for the call', () => {
    open(stageOne(talking()));
    expect(screen.getByText('No statistics yet')).toBeInTheDocument();
    expect(screen.getAllByText('Not reported').length).toBeGreaterThan(10);
  });

  it('shows a reported zero as a figure, not as not reported', () => {
    open(
      stageOne(talking(), {
        reported: { [CALL_ID]: { ...NOTHING, lossPercent: 0, packetsLost: 0 } },
      }),
    );
    expect(screen.getByText('0.0%')).toBeInTheDocument();
    const lost = screen.getByText('Packets lost');
    expect(lost.nextElementSibling).toHaveTextContent('0');
    expect(lost.nextElementSibling).not.toHaveTextContent('Not reported');
  });

  it('renders every reported figure and warns about loss', () => {
    open(
      stageOne(talking(), {
        reported: { [CALL_ID]: EVERYTHING },
        localAddress: '192.0.2.24',
        publicAddress: '203.0.113.50',
        registrations: [
          { accountId: 'a', label: 'Sales line', renewsInMinutes: 9, registered: true },
        ],
      }),
    );
    expect(screen.getByText('PCMA')).toBeInTheDocument();
    expect(screen.getByText('4.2%')).toBeInTheDocument();
    expect(screen.getByText('12 ms')).toBeInTheDocument();
    expect(screen.getByText('88 ms')).toBeInTheDocument();
    expect(screen.getByText('3.1')).toBeInTheDocument();
    expect(screen.getByText('Through a relay')).toBeInTheDocument();
    expect(screen.getByText('TLS')).toBeInTheDocument();
    expect(screen.getByText('SRTP with DTLS')).toBeInTheDocument();
    expect(screen.getByText('192.0.2.9:40000')).toBeInTheDocument();
    expect(screen.getByText('198.51.100.4:30000')).toBeInTheDocument();
    expect(screen.getByText('12,000')).toBeInTheDocument();
    expect(screen.getByText('Audio may break up')).toBeInTheDocument();
    expect(screen.queryByText('Not reported')).not.toBeInTheDocument();
  });

  it('takes the figures of the focused call, not of another call', () => {
    open(
      stageOne(talking(), {
        reported: { 'call-other': EVERYTHING, [CALL_ID]: { ...NOTHING, codec: 'G722' } },
      }),
    );
    expect(screen.getByText('G722')).toBeInTheDocument();
    expect(screen.queryByText('PCMA')).not.toBeInTheDocument();
  });

  it('follows the figures when they arrive later', () => {
    const backend = open(stageOne(talking(), { reported: { [CALL_ID]: NOTHING } }));
    expect(screen.queryByText('PCMA')).not.toBeInTheDocument();
    backend.setDiagnostics({ reported: { [CALL_ID]: EVERYTHING } });
    expect(screen.getByText('PCMA')).toBeInTheDocument();
  });

  it('keeps the idle state while the call is still ringing', () => {
    const ringing = makeCall(CALL_ID, MARCUS, SALES_LINE_ID, { phase: 'ringing' });
    open(stageOne({ calls: [ringing], focusedCallId: CALL_ID }));
    expect(screen.getByText('No call in progress')).toBeInTheDocument();
  });
});

describe('export', () => {
  it('asks the backend for one export per click', async () => {
    const user = userEvent.setup();
    const backend = open(stageOne());
    await user.click(exportButton());
    expect(backend.exported).toHaveBeenCalledTimes(1);
  });

  it('cannot be started again while an export runs', async () => {
    const user = userEvent.setup();
    const backend = open(stageOne({}, { exportStatus: 'running' }));
    expect(exportButton()).toBeDisabled();
    expect(exportButton()).toHaveAttribute('aria-busy', 'true');
    expect(exportButton()).toHaveTextContent('Exporting…');
    await user.click(exportButton());
    await user.type(exportButton(), '{Enter} ');
    expect(backend.exported).not.toHaveBeenCalled();
    backend.setDiagnostics({ exportStatus: 'idle' });
    expect(exportButton()).toBeEnabled();
  });

  it('shows the file name and size and no truncation note after a clean save', () => {
    open(stageOne({}, { exportStatus: 'saved', lastExport: SAVED }));
    expect(
      screen.getByText('Saved hail-diagnostics-20261207-101500.tar (123.5 kB).'),
    ).toBeInTheDocument();
    expect(screen.queryByText(/left out/)).not.toBeInTheDocument();
  });

  it.each([
    '/Users/ana/private/hail-diagnostics.tar',
    'C:\\Users\\ana\\private\\hail-diagnostics.tar',
  ])('notes truncated logs and never shows a directory of %s', (fileName) => {
    const exported: DiagnosticsExport = { fileName, bytes: 2048, logsTruncated: true };
    open(stageOne({}, { exportStatus: 'saved', lastExport: exported }));
    expect(screen.getByText('Saved hail-diagnostics.tar (2 kB).')).toBeInTheDocument();
    expect(screen.getByText('Older log lines did not fit and were left out.')).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent('Users');
    expect(document.body).not.toHaveTextContent('private');
  });

  it('asks for another name when the file exists, without the general failure alert', () => {
    open(stageOne({}, { exportStatus: 'already-exists' }));
    expect(screen.getByText('That name is already taken')).toBeInTheDocument();
    expect(screen.getByText(/Export again and choose another name/)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.queryByText('The bundle was not saved')).not.toBeInTheDocument();
    expect(exportButton()).toBeEnabled();
  });

  it('reports a failure as an alert and allows another try', async () => {
    const user = userEvent.setup();
    const backend = open(stageOne({}, { exportStatus: 'failed' }));
    expect(screen.getByRole('alert')).toHaveTextContent('The bundle was not saved');
    expect(screen.queryByText('That name is already taken')).not.toBeInTheDocument();
    await user.click(exportButton());
    expect(backend.exported).toHaveBeenCalledTimes(1);
  });

  it('stays silent after a cancelled dialog', () => {
    open(stageOne({}, { exportStatus: 'idle', lastExport: null }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.queryByText('That name is already taken')).not.toBeInTheDocument();
    expect(screen.queryByText(/^Saved /)).not.toBeInTheDocument();
  });

  it('waits for the core and explains why', () => {
    const base = stageOne();
    open({ ...base, core: { ...base.core, status: 'starting' } });
    expect(exportButton()).toBeDisabled();
    expect(
      screen.getByText('Export is available once the app has finished starting.'),
    ).toBeInTheDocument();
  });

  it('still exports while offline', async () => {
    const user = userEvent.setup();
    const backend = open(stageOne({ network: 'offline' }));
    await user.click(exportButton());
    expect(backend.exported).toHaveBeenCalledTimes(1);
  });
});

describe('texts and roles', () => {
  it('shows no raw translation keys in any state', () => {
    open(
      stageOne(talking(), {
        reported: { [CALL_ID]: EVERYTHING },
        exportStatus: 'saved',
        lastExport: { ...SAVED, logsTruncated: true },
      }),
    );
    expect(document.body.textContent).not.toMatch(/app\.diag\.|app\.account\./);
  });

  it('names the screen parts for assistive technology', () => {
    open(stageOne());
    expect(screen.getByRole('button', { name: 'Back' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Diagnostics bundle' })).toBeInTheDocument();
    expect(screen.getAllByRole('status').length).toBeGreaterThan(0);
  });
});

describe('mock mode', () => {
  it('shows the mock call figures and saves through the mock backend', async () => {
    const user = userEvent.setup();
    window.location.hash = '#/diagnostics';
    render(<App backend={new MockBackend('diag-good')} showDevTools={false} />);
    expect(screen.getByText('Opus')).toBeInTheDocument();
    expect(screen.queryByText('No statistics yet')).not.toBeInTheDocument();
    expect(
      screen.getByRole('img', { name: 'Packet loss and jitter over the last minute' }),
    ).toBeInTheDocument();
    await user.click(exportButton());
    expect(screen.getByText(/^Saved hail-diagnostics-.*\.tar \(/)).toBeInTheDocument();
  });
});

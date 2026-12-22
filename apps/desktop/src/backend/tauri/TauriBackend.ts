import { Channel, convertFileSrc, invoke } from '@tauri-apps/api/core';
import type { InvokeArgs } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type {
  AppSnapshot,
  BackendActions,
  IncomingCall,
  DirectoryQuery,
  DirectorySearchResult,
  HailBackend,
  HistoryPageQuery,
  HistoryPageResult,
  SnapshotListener,
  Unsubscribe,
} from '../types';
import { AVATAR_SCHEME, avatarSource } from '../avatar';
import { emptySnapshot } from '../snapshot';
import { CallCommands } from './calls';
import { CallMirror } from './callState';
import {
  CORE_START_COMMAND,
  INCOMING_SUBSCRIBE_COMMAND,
  INCOMING_WINDOW_LABEL,
  MAIN_WINDOW_LABEL,
  STATE_SUBSCRIBE_COMMAND,
  parseCommandError,
  parseCoreStatus,
} from './contract';
import type { CommandErrorCode, IncomingCallPayload, RequestCommand, WireState } from './contract';
import { exportDiagnostics } from './diagnostics';
import type { ExportPatch } from './diagnostics';
import { Queries } from './queries';
import { settingsActions } from './settings';
import { applyWire } from './state';
import { parseIncomingMessage, parseStreamMessage } from './wire';

type ActionName = keyof BackendActions;

const TICK_MS = 1000;

const EXPECTED_ERRORS: ReadonlySet<CommandErrorCode> = new Set<CommandErrorCode>([
  'cancelled',
  'busy',
  'refused',
]);

function incomingCall(payload: IncomingCallPayload): IncomingCall {
  return {
    id: payload.callId,
    party: { name: payload.name, number: payload.number, extension: null },
    accountId: '',
    accountLabel: payload.accountLabel,
    waiting: payload.waiting,
  };
}

function describe(error: unknown): string {
  const code = parseCommandError(error);
  if (code !== null) {
    return code;
  }
  return error instanceof Error ? error.message : String(error);
}

export class TauriBackend implements HailBackend {
  readonly kind = 'tauri';
  readonly dev = null;
  readonly actions: BackendActions;
  private snapshot: AppSnapshot = emptySnapshot();
  private readonly listeners = new Set<SnapshotListener>();
  private generation = 0;
  private stream = 0;
  private lastRev: number | null = null;
  private wire: WireState | null = null;
  private signInAtMs = 0;
  private readonly windowLabel: string | undefined;
  private readonly queries = new Queries((patch) => {
    this.commit(patch);
  });
  private readonly mirror = new CallMirror();
  private ticker: ReturnType<typeof setInterval> | null = null;
  private incomingRev = -1;
  private readonly calls = new CallCommands({
    snapshot: () => this.snapshot,
    calls: () => this.wire?.calls ?? [],
    report: (error) => {
      this.commit({ error });
    },
    focus: (callId) => {
      if (this.snapshot.calls.some((call) => call.id === callId)) {
        this.commit({ focusedCallId: callId });
      }
    },
    echo: (callId, digits) => {
      this.mirror.echo(callId, digits);
      this.refreshCalls();
    },
  });

  constructor(windowLabel?: string) {
    this.windowLabel = windowLabel;
    const na = (name: ActionName) => () => {
      this.commit({ error: { code: 'not-available', detail: name } });
    };
    this.actions = {
      submitAddress: (address) => {
        this.send('signin_discover', { address });
      },
      chooseSignInMethod: (methodId) => {
        this.send('signin_choose_method', { methodId });
      },
      submitChallenge: (values) => {
        this.answer(values);
      },
      signInBack: () => {
        this.send('signin_back');
      },
      signInRestart: () => {
        this.send('signin_restart');
      },
      continueWithoutServer: () => {
        this.send('signin_skip');
      },
      signOut: () => {
        this.send('session_sign_out');
      },
      dismissRevoked: () => {
        this.send('session_ack_revoked');
      },
      toggleFavourite: na('toggleFavourite'),
      clearHistory: () => {
        this.run(this.queries.clearHistory());
      },
      retryDirectory: na('retryDirectory'),
      markHistorySeen: () => {
        this.run(this.queries.markHistorySeen());
      },
      setAccountRing: na('setAccountRing'),
      setNoiseReduction: na('setNoiseReduction'),
      setAutoGain: na('setAutoGain'),
      playTest: na('playTest'),
      checkForUpdates: na('checkForUpdates'),
      installUpdate: na('installUpdate'),
      setTrace: na('setTrace'),
      exportDiagnostics: () => {
        void this.exportDiagnostics();
      },
      dismissError: () => {
        this.commit({ error: null });
      },
      ...settingsActions((error) => {
        this.commit({ error });
      }),
      ...this.calls.actions,
    };
  }

  getSnapshot(): AppSnapshot {
    return this.snapshot;
  }

  subscribe(listener: SnapshotListener): Unsubscribe {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  async start(): Promise<void> {
    const generation = ++this.generation;
    this.stream += 1;
    const label = this.windowLabel ?? getCurrentWindow().label;
    if (label === INCOMING_WINDOW_LABEL) {
      await this.subscribeIncoming(generation).catch((error: unknown) => {
        this.fail(generation, error);
      });
      return;
    }
    if (label !== MAIN_WINDOW_LABEL) {
      return;
    }
    this.commit({ core: { status: 'starting', dataDirReady: false } });
    try {
      const started = await invoke<unknown>(CORE_START_COMMAND);
      if (generation !== this.generation) {
        return;
      }
      const core = parseCoreStatus(started);
      if (core === null) {
        throw new Error('core_start returned an unexpected payload');
      }
      this.commit({ core });
    } catch (error) {
      if (generation === this.generation) {
        this.commit({
          core: { status: 'failed', dataDirReady: false },
          error: { code: 'core-failed', detail: describe(error) },
        });
      }
      return;
    }
    await this.subscribeState(generation).catch((error: unknown) => {
      this.fail(generation, error);
    });
  }

  stop(): Promise<void> {
    this.generation += 1;
    this.stream += 1;
    this.queries.reset();
    this.calls.reset();
    this.mirror.reset();
    this.stopTicker();
    return Promise.resolve();
  }

  historyPage(query: HistoryPageQuery): Promise<HistoryPageResult> {
    return this.queries.historyPage(query);
  }

  deleteHistoryEntry(id: string): Promise<void> {
    return this.queries.deleteHistoryEntry(id);
  }

  searchDirectory(query: DirectoryQuery): Promise<DirectorySearchResult> {
    return this.queries.searchDirectory(query);
  }

  avatarUrl(userId: string, token: string): string | null {
    return avatarSource(convertFileSrc('', AVATAR_SCHEME), userId, token);
  }

  private run(work: Promise<void>): void {
    const generation = this.generation;
    work.catch((error: unknown) => {
      this.fail(generation, error);
    });
  }

  private async subscribeState(generation: number): Promise<void> {
    const stream = ++this.stream;
    this.lastRev = null;
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => {
      if (generation === this.generation && stream === this.stream) {
        this.receive(message, generation);
      }
    };
    await invoke(STATE_SUBSCRIBE_COMMAND, { onMessage: channel });
  }

  private async subscribeIncoming(generation: number): Promise<void> {
    this.incomingRev = -1;
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => {
      if (generation === this.generation) {
        this.receiveIncoming(message);
      }
    };
    await invoke(INCOMING_SUBSCRIBE_COMMAND, { onMessage: channel });
  }

  private receiveIncoming(raw: unknown): void {
    const message = parseIncomingMessage(raw);
    if (message === null) {
      this.commit({ error: { code: 'core-event-invalid', detail: null } });
      return;
    }
    if (message.rev < this.incomingRev) {
      return;
    }
    this.incomingRev = message.rev;
    this.commit({ incoming: message.calls.map(incomingCall) });
  }

  private resubscribe(generation: number): void {
    this.subscribeState(generation).catch((error: unknown) => {
      this.fail(generation, error);
    });
  }

  private fail(generation: number, error: unknown): void {
    if (generation === this.generation) {
      this.commit({ error: { code: 'core-failed', detail: describe(error) } });
    }
  }

  private receive(raw: unknown, generation: number): void {
    const message = parseStreamMessage(raw);
    if (message === null) {
      this.commit({ error: { code: 'core-event-invalid', detail: null } });
      if (this.lastRev !== null) {
        this.resubscribe(generation);
      }
      return;
    }
    const last = this.lastRev;
    if (last !== null && message.rev <= last) {
      return;
    }
    if (message.type === 'snapshot') {
      this.lastRev = message.rev;
      this.signInAtMs = Date.now();
      this.show(message.state);
      this.run(this.queries.follow(message.state.history, true));
      return;
    }
    if (last === null || this.wire === null || message.rev !== last + 1) {
      this.resubscribe(generation);
      return;
    }
    this.lastRev = message.rev;
    if (message.type === 'slice') {
      if (message.patch.signIn !== undefined) {
        this.signInAtMs = Date.now();
      }
      this.show({ ...this.wire, ...message.patch });
      if (message.patch.history !== undefined) {
        this.run(this.queries.follow(message.patch.history, false));
      }
    }
  }

  private show(wire: WireState): void {
    this.wire = wire;
    const applied = applyWire(this.snapshot, wire, this.signInAtMs);
    this.snapshot = { ...applied, ...this.mirror.view(applied, wire, Date.now()) };
    this.tickWhileCalling();
    this.notify();
  }

  private refreshCalls(): void {
    if (this.wire !== null) {
      this.commit(this.mirror.view(this.snapshot, this.wire, Date.now()));
    }
  }

  private tickWhileCalling(): void {
    if (this.snapshot.calls.length === 0) {
      this.stopTicker();
    } else {
      this.ticker ??= setInterval(() => {
        this.refreshCalls();
      }, TICK_MS);
    }
  }

  private stopTicker(): void {
    if (this.ticker !== null) {
      clearInterval(this.ticker);
      this.ticker = null;
    }
  }

  private answer(values: Readonly<Record<string, string>>): void {
    const challenge = this.wire?.signIn.challenge ?? null;
    if (challenge === null) {
      return;
    }
    const names = new Set(challenge.fields.map((field) => field.name));
    const answered = Object.fromEntries(Object.entries(values).filter(([name]) => names.has(name)));
    this.send('signin_answer', { stepId: challenge.stepId, values: answered });
  }

  private send(command: RequestCommand, args?: InvokeArgs): void {
    const generation = this.generation;
    const sent = args === undefined ? invoke(command) : invoke(command, args);
    sent.catch((error: unknown) => {
      this.refused(generation, error);
    });
  }

  private refused(generation: number, error: unknown): void {
    const code = parseCommandError(error) ?? 'failed';
    if (generation !== this.generation || EXPECTED_ERRORS.has(code)) {
      return;
    }
    this.commit({ error: { code: 'command-failed', detail: code } });
  }

  private async exportDiagnostics(): Promise<void> {
    if (this.snapshot.diagnostics.exportStatus === 'running') {
      return;
    }
    this.commitDiagnostics({ exportStatus: 'running', lastExport: null });
    this.commitDiagnostics(await exportDiagnostics());
  }

  private commitDiagnostics(patch: ExportPatch): void {
    this.commit({ diagnostics: { ...this.snapshot.diagnostics, ...patch } });
  }

  private commit(patch: Partial<AppSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...patch };
    this.notify();
  }

  private notify(): void {
    for (const listener of this.listeners) {
      listener();
    }
  }
}

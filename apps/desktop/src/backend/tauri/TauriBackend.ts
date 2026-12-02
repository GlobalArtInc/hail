import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type {
  AppSnapshot,
  BackendActions,
  CoreState,
  HailBackend,
  SnapshotListener,
  Unsubscribe,
} from '../types';
import { baseSnapshot } from '../mock/fixtures';
import {
  CORE_EVENT_NAME,
  CORE_START_COMMAND,
  CORE_STATUS_COMMAND,
  MAIN_WINDOW_LABEL,
  parseCommandError,
  parseCoreEvent,
  parseCoreStatus,
} from './contract';

export const TAURI_ACTION_NAMES = [
  'submitAddress',
  'chooseSignInMethod',
  'submitChallenge',
  'signInBack',
  'signInRestart',
  'continueWithoutServer',
  'signOut',
  'dismissRevoked',
  'retryRegistration',
  'placeCall',
  'answer',
  'decline',
  'hangUp',
  'toggleHold',
  'toggleMute',
  'focusCall',
  'sendDtmf',
  'transferNow',
  'transferTalkFirst',
  'completeTransfer',
  'cancelTransfer',
  'toggleFavourite',
  'clearHistory',
  'retryDirectory',
  'markHistorySeen',
  'setDoNotDisturb',
  'setAccountRing',
  'addPersonalAccount',
  'removeAccount',
  'setAudioInput',
  'setAudioOutput',
  'setAudioRinger',
  'setNoiseReduction',
  'setAutoGain',
  'playTest',
  'checkForUpdates',
  'installUpdate',
  'setTrace',
  'exportDiagnostics',
] as const satisfies readonly (keyof BackendActions)[];

function emptySnapshot(): AppSnapshot {
  return {
    ...baseSnapshot(),
    core: { status: 'stopped', dataDirReady: false },
    session: 'needs-sign-in',
    user: null,
    accounts: [],
    contacts: [],
    history: [],
    newMissedCount: 0,
    voicemailCount: 0,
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
  private unlisten: UnlistenFn | null = null;
  private generation = 0;
  private readonly windowLabel: string | undefined;

  constructor(windowLabel?: string) {
    this.windowLabel = windowLabel;
    const entries = TAURI_ACTION_NAMES.map((name) => [
      name,
      () => {
        this.commit({ error: { code: 'not-available', detail: name } });
      },
    ]);
    const unsupported = Object.fromEntries(entries) as unknown as BackendActions;
    this.actions = {
      ...unsupported,
      dismissError: () => {
        this.commit({ error: null });
      },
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
    if ((this.windowLabel ?? getCurrentWindow().label) !== MAIN_WINDOW_LABEL) {
      return;
    }
    this.setCore({ status: 'starting', dataDirReady: false });
    try {
      const unlisten = await listen<unknown>(CORE_EVENT_NAME, (event) => {
        this.onCoreEvent(event.payload);
      });
      if (generation !== this.generation) {
        unlisten();
        return;
      }
      this.unlisten = unlisten;
      const started = await invoke<unknown>(CORE_START_COMMAND);
      if (generation !== this.generation) {
        return;
      }
      const status = parseCoreStatus(started);
      if (status === null) {
        throw new Error('core_start returned an unexpected payload');
      }
      this.setCore(status);
    } catch (error) {
      if (generation !== this.generation) {
        return;
      }
      this.setCore({ status: 'failed', dataDirReady: false });
      this.commit({ error: { code: 'core-failed', detail: describe(error) } });
    }
  }

  stop(): Promise<void> {
    this.generation += 1;
    if (this.unlisten !== null) {
      this.unlisten();
      this.unlisten = null;
    }
    return Promise.resolve();
  }

  private onCoreEvent(payload: unknown): void {
    const event = parseCoreEvent(payload);
    if (event === null) {
      this.commit({ error: { code: 'core-event-invalid', detail: null } });
      return;
    }
    if (event.kind === 'started') {
      this.setCore({ status: 'running', dataDirReady: true });
      return;
    }
    void this.refreshStatus();
  }

  private async refreshStatus(): Promise<void> {
    try {
      const status = parseCoreStatus(await invoke<unknown>(CORE_STATUS_COMMAND));
      if (status === null) {
        throw new Error('core_status returned an unexpected payload');
      }
      this.setCore(status);
    } catch (error) {
      this.commit({ error: { code: 'core-failed', detail: describe(error) } });
    }
  }

  private setCore(core: CoreState): void {
    this.commit({ core });
  }

  private commit(patch: Partial<AppSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...patch };
    for (const listener of this.listeners) {
      listener();
    }
  }
}

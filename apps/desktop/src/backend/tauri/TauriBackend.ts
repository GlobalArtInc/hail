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

type ActionName = keyof BackendActions;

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
  private subscription: Promise<UnlistenFn> | null = null;
  private generation = 0;
  private readonly windowLabel: string | undefined;

  constructor(windowLabel?: string) {
    this.windowLabel = windowLabel;
    const na = (name: ActionName) => () => {
      this.commit({ error: { code: 'not-available', detail: name } });
    };
    this.actions = {
      submitAddress: na('submitAddress'),
      chooseSignInMethod: na('chooseSignInMethod'),
      submitChallenge: na('submitChallenge'),
      signInBack: na('signInBack'),
      signInRestart: na('signInRestart'),
      continueWithoutServer: na('continueWithoutServer'),
      signOut: na('signOut'),
      dismissRevoked: na('dismissRevoked'),
      retryRegistration: na('retryRegistration'),
      placeCall: na('placeCall'),
      answer: na('answer'),
      decline: na('decline'),
      hangUp: na('hangUp'),
      toggleHold: na('toggleHold'),
      toggleMute: na('toggleMute'),
      focusCall: na('focusCall'),
      sendDtmf: na('sendDtmf'),
      transferNow: na('transferNow'),
      transferTalkFirst: na('transferTalkFirst'),
      completeTransfer: na('completeTransfer'),
      cancelTransfer: na('cancelTransfer'),
      toggleFavourite: na('toggleFavourite'),
      clearHistory: na('clearHistory'),
      retryDirectory: na('retryDirectory'),
      markHistorySeen: na('markHistorySeen'),
      setDoNotDisturb: na('setDoNotDisturb'),
      setAccountRing: na('setAccountRing'),
      addPersonalAccount: na('addPersonalAccount'),
      removeAccount: na('removeAccount'),
      setAudioInput: na('setAudioInput'),
      setAudioOutput: na('setAudioOutput'),
      setAudioRinger: na('setAudioRinger'),
      setNoiseReduction: na('setNoiseReduction'),
      setAutoGain: na('setAutoGain'),
      playTest: na('playTest'),
      checkForUpdates: na('checkForUpdates'),
      installUpdate: na('installUpdate'),
      setTrace: na('setTrace'),
      exportDiagnostics: na('exportDiagnostics'),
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
    let subscription: Promise<UnlistenFn> | null = null;
    try {
      await this.release();
      if (generation !== this.generation) {
        return;
      }
      subscription = listen<unknown>(CORE_EVENT_NAME, (event) => {
        if (generation === this.generation) {
          this.onCoreEvent(event.payload);
        }
      });
      this.subscription = subscription;
      await subscription;
      if (generation !== this.generation) {
        return;
      }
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
      if (subscription !== null && this.subscription === subscription) {
        this.subscription = null;
      }
      if (generation !== this.generation) {
        return;
      }
      this.setCore({ status: 'failed', dataDirReady: false });
      this.commit({ error: { code: 'core-failed', detail: describe(error) } });
    }
  }

  stop(): Promise<void> {
    this.generation += 1;
    return this.release();
  }

  private async release(): Promise<void> {
    const subscription = this.subscription;
    this.subscription = null;
    if (subscription !== null) {
      const unlisten = await subscription;
      unlisten();
    }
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

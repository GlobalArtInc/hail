import type {
  AppSnapshot,
  AudioTest,
  BackendActions,
  Call,
  DevControls,
  DirectoryQuery,
  DirectorySearchResult,
  HailBackend,
  HistoryEntry,
  HistoryPageQuery,
  HistoryPageResult,
  Party,
  PersonalAccountDraft,
  SignInState,
  SignInStep,
  SnapshotListener,
  Unsubscribe,
} from '../types';
import { mockAvatarUrl } from './avatar';
import { dialable } from './dial';
import { mockDirectoryPage, mockHistoryPage } from './lookup';
import { deriveDiagnostics } from './diagnostics';
import { selectAudio } from './audio';
import { createPersonal, updatePersonal } from './personal';
import { DEFAULT_ACCOUNTS, MOCK_USER, SIGN_IN_START, makeCall } from './fixtures';
import { SCENARIOS, buildScenario, hasScenario } from './scenarios';
import {
  PROVISIONING_TARGET,
  SIGN_IN_STEPS,
  advanceProvisioning,
  afterChallenge,
  resolveAddress,
  signInStateFor,
  startMethod,
  startProvisioning,
} from './signin';

const TICK_MS = 1000;
const RESOLVE_MS = 600;
const RING_MS = 1500;
const PROVISION_MS = 700;
const BROWSER_MS = 1500;
const UPDATE_CHECK_MS = 1200;
const MOCK_EXPORT_BYTES = 48_640;
const BROWSER_STEPS: readonly SignInStep[] = [
  'challenge',
  'challenge-error',
  'locked',
  'browser',
  'newer',
];

export class MockBackend implements HailBackend {
  readonly kind = 'mock';
  readonly actions: BackendActions;
  readonly dev: DevControls;
  private snapshot: AppSnapshot;
  private readonly listeners = new Set<SnapshotListener>();
  private readonly timeouts = new Set<ReturnType<typeof setTimeout>>();
  private ticker: ReturnType<typeof setInterval> | null = null;
  private tick = 0;
  private serial = 0;
  private signInEpoch = 0;
  private autoStarted = false;

  constructor(initialScenario = 'ready') {
    this.snapshot = this.finish(
      buildScenario(hasScenario(initialScenario) ? initialScenario : 'ready', false),
    );
    this.actions = this.createActions();
    this.dev = this.createDevControls();
  }

  getSnapshot(): AppSnapshot {
    return this.snapshot;
  }

  historyPage(query: HistoryPageQuery): Promise<HistoryPageResult> {
    try {
      return Promise.resolve(mockHistoryPage(this.snapshot.history, query));
    } catch {
      return Promise.reject(new Error('invalid_argument'));
    }
  }

  deleteHistoryEntry(id: string): Promise<void> {
    if (!this.snapshot.history.some((entry) => entry.id === id)) {
      return Promise.reject(new Error('not_found'));
    }
    this.commit({ history: this.snapshot.history.filter((entry) => entry.id !== id) });
    return Promise.resolve();
  }

  searchDirectory(query: DirectoryQuery): Promise<DirectorySearchResult> {
    const { network, directoryStatus, contacts } = this.snapshot;
    if (network === 'offline' || directoryStatus === 'error') {
      return Promise.resolve({ status: 'unavailable', retryAfterSecs: null });
    }
    try {
      const page = mockDirectoryPage(contacts, query.text, query.cursor);
      if (directoryStatus === 'loading') {
        return new Promise((resolve) => {
          this.schedule(() => {
            resolve(page);
          }, RESOLVE_MS);
        });
      }
      return Promise.resolve(page);
    } catch {
      return Promise.reject(new Error('invalid_argument'));
    }
  }

  avatarUrl(userId: string, token: string): string | null {
    return mockAvatarUrl(userId, token);
  }

  subscribe(listener: SnapshotListener): Unsubscribe {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  start(): Promise<void> {
    this.syncTicker();
    return Promise.resolve();
  }

  stop(): Promise<void> {
    for (const handle of this.timeouts) {
      clearTimeout(handle);
    }
    this.timeouts.clear();
    this.stopTicker();
    return Promise.resolve();
  }

  private finish(next: AppSnapshot): AppSnapshot {
    return { ...next, diagnostics: deriveDiagnostics(next, this.tick) };
  }

  private commit(patch: Partial<AppSnapshot>): void {
    this.snapshot = this.finish({ ...this.snapshot, ...patch });
    this.syncTicker();
    for (const listener of this.listeners) {
      listener();
    }
  }

  private schedule(action: () => void, delayMs: number): void {
    const handle = setTimeout(() => {
      this.timeouts.delete(handle);
      action();
    }, delayMs);
    this.timeouts.add(handle);
  }

  private needsTicker(): boolean {
    return this.snapshot.calls.length > 0 || this.snapshot.audio.test !== 'idle';
  }

  private syncTicker(): void {
    if (this.needsTicker() && this.ticker === null) {
      this.ticker = setInterval(() => {
        this.onTick();
      }, TICK_MS);
    } else if (!this.needsTicker()) {
      this.stopTicker();
    }
  }

  private stopTicker(): void {
    if (this.ticker !== null) {
      clearInterval(this.ticker);
      this.ticker = null;
    }
  }

  private onTick(): void {
    this.tick += 1;
    const calls = this.snapshot.calls.map((call): Call => {
      if (call.phase === 'talking') {
        return { ...call, elapsedSeconds: call.elapsedSeconds + 1 };
      }
      if (call.phase === 'held' || call.phase === 'consult-waiting') {
        return { ...call, heldSeconds: call.heldSeconds + 1 };
      }
      return call;
    });
    const testing = this.snapshot.audio.test !== 'idle';
    const levelPercent = testing
      ? Math.round(45 + 35 * Math.sin(this.tick))
      : this.snapshot.audio.levelPercent;
    this.commit({
      calls,
      nowMs: this.snapshot.nowMs + TICK_MS,
      audio: { ...this.snapshot.audio, levelPercent },
    });
  }

  private nextId(prefix: string): string {
    this.serial += 1;
    return `${prefix}-${String(this.serial)}`;
  }

  private updateCall(callId: string, change: (call: Call) => Call): void {
    this.commit({
      calls: this.snapshot.calls.map((call) => (call.id === callId ? change(call) : call)),
    });
  }

  private historyFor(call: Call): HistoryEntry {
    const answered = call.phase !== 'ringing';
    return {
      id: this.nextId('hist'),
      direction: call.direction,
      outcome: answered ? 'answered' : 'no-answer',
      party: call.party,
      accountId: call.accountId,
      startedAtMs: this.snapshot.nowMs - call.elapsedSeconds * 1000,
      durationSeconds: call.elapsedSeconds,
    };
  }

  private removeCalls(ids: readonly string[]): void {
    const transfer = this.snapshot.transfer;
    const dissolved =
      transfer !== null &&
      (ids.includes(transfer.originalCallId) || ids.includes(transfer.consultCallId));
    const removed = this.snapshot.calls.filter((call) => ids.includes(call.id));
    const remaining = this.snapshot.calls.filter((call) => !ids.includes(call.id));
    const resumed = remaining.map((call): Call => {
      if (dissolved && call.id === transfer.originalCallId && call.phase === 'consult-waiting') {
        return { ...call, phase: 'talking' };
      }
      return remaining.length === 1 && call.phase === 'held' ? { ...call, phase: 'talking' } : call;
    });
    const preferred =
      dissolved && ids.includes(transfer.consultCallId)
        ? transfer.originalCallId
        : this.snapshot.focusedCallId;
    const focused = resumed.some((call) => call.id === preferred)
      ? preferred
      : (resumed[0]?.id ?? null);
    this.commit({
      calls: resumed,
      focusedCallId: focused,
      transfer: dissolved ? null : transfer,
      history: [...removed.map((call) => this.historyFor(call)), ...this.snapshot.history],
    });
  }

  private clearTransferRequest(transferId: string): void {
    this.commit({
      calls: this.snapshot.calls.map((call) =>
        call.transferRequest?.id === transferId ? { ...call, transferRequest: null } : call,
      ),
    });
  }

  private holdTalking(except: string | null): readonly Call[] {
    return this.snapshot.calls.map((call) =>
      call.phase === 'talking' && call.id !== except ? { ...call, phase: 'held' as const } : call,
    );
  }

  private setSignIn(next: SignInState): void {
    this.signInEpoch += 1;
    this.commit({ signIn: next });
  }

  private completeSignIn(): void {
    this.commit({
      session: 'signed-in',
      user: MOCK_USER,
      accounts: DEFAULT_ACCOUNTS,
      revoked: false,
      signIn: SIGN_IN_START,
    });
  }

  private runProvisioning(): void {
    this.schedule(() => {
      if (this.snapshot.signIn.step !== 'provisioning') {
        return;
      }
      const next = advanceProvisioning(this.snapshot.signIn);
      this.setSignIn(next);
      if (next.provisioningDone >= PROVISIONING_TARGET) {
        this.schedule(() => {
          this.completeSignIn();
        }, PROVISION_MS);
      } else {
        this.runProvisioning();
      }
    }, PROVISION_MS);
  }

  private waitForBrowser(): void {
    if (this.snapshot.signIn.step !== 'browser') {
      return;
    }
    const epoch = this.signInEpoch;
    this.schedule(() => {
      if (epoch === this.signInEpoch) {
        this.beginProvisioning();
      }
    }, BROWSER_MS);
  }

  private beginProvisioning(): void {
    this.setSignIn(startProvisioning(this.snapshot.signIn));
    this.runProvisioning();
  }

  private placeCall(accountId: string, target: Party): void {
    const account = this.snapshot.accounts.find((entry) => entry.id === accountId);
    if (account?.status !== 'registered') {
      this.commit({ error: { code: 'account-unavailable', detail: null } });
      return;
    }
    if (!dialable(target)) {
      this.commit({ error: { code: 'invalid-target', detail: null } });
      return;
    }
    const id = this.nextId('call');
    const call = makeCall(id, target, accountId, { phase: 'ringing', signalling: 'ringing' });
    this.commit({
      calls: [...this.holdTalking(null), call],
      focusedCallId: id,
    });
    this.schedule(() => {
      this.updateCall(id, (entry) =>
        entry.phase === 'ringing' ? { ...entry, phase: 'talking', signalling: null } : entry,
      );
    }, RING_MS);
  }

  private switchTo(callId: string): void {
    const target = this.snapshot.calls.find((call) => call.id === callId);
    if (target === undefined || target.phase === 'consult-waiting' || target.phase === 'ringing') {
      return;
    }
    const held = this.holdTalking(callId);
    this.commit({
      calls: held.map((call) =>
        call.id === callId ? { ...call, phase: 'talking' as const } : call,
      ),
      focusedCallId: callId,
    });
  }

  private startConsult(callId: string, target: Party): void {
    const original = this.snapshot.calls.find((call) => call.id === callId);
    if (original === undefined) {
      return;
    }
    const consultId = this.nextId('call');
    const consult = makeCall(consultId, target, original.accountId, { elapsedSeconds: 0 });
    this.commit({
      calls: [
        ...this.snapshot.calls.map((call) =>
          call.id === callId
            ? { ...call, phase: 'consult-waiting' as const, heldSeconds: 0 }
            : call,
        ),
        consult,
      ],
      focusedCallId: consultId,
      transfer: { originalCallId: callId, consultCallId: consultId },
    });
  }

  private addPersonal(draft: PersonalAccountDraft): void {
    if (!this.personalChangesAllowed()) {
      this.commit({ error: { code: 'personal-accounts-off', detail: null } });
      return;
    }
    const account = createPersonal(this.nextId('acc'), draft, this.snapshot.nowMs);
    if (account === null) {
      this.commit({ error: { code: 'invalid-account', detail: null } });
      return;
    }
    this.commit({ accounts: [...this.snapshot.accounts, account] });
  }

  private personalChangesAllowed(): boolean {
    const { personalAccountsAllowed, personalAccountsViewOnly } = this.snapshot.settings;
    return personalAccountsAllowed && !personalAccountsViewOnly;
  }

  private changePersonal(accountId: string, draft: PersonalAccountDraft): void {
    if (!this.personalChangesAllowed()) {
      this.commit({ error: { code: 'personal-accounts-off', detail: null } });
      return;
    }
    const current = this.snapshot.accounts.find(
      (account) => account.id === accountId && account.kind === 'personal',
    );
    const changed = current === undefined ? null : updatePersonal(current, draft);
    if (changed === null) {
      this.commit({ error: { code: 'invalid-account', detail: null } });
      return;
    }
    this.commit({
      accounts: this.snapshot.accounts.map((account) => (account === current ? changed : account)),
    });
  }

  private createActions(): BackendActions {
    return {
      submitAddress: (address) => {
        const trimmed = address.trim();
        if (trimmed === '') {
          return;
        }
        this.autoStarted = false;
        this.setSignIn({ ...SIGN_IN_START, step: 'resolving', address: trimmed, domain: null });
        const epoch = this.signInEpoch;
        this.schedule(() => {
          if (epoch === this.signInEpoch) {
            const next = resolveAddress(trimmed, this.snapshot.network === 'offline');
            this.autoStarted = next.step === 'browser' || next.step === 'challenge';
            this.setSignIn(next);
            this.waitForBrowser();
          }
        }, RESOLVE_MS);
      },
      chooseSignInMethod: (methodId) => {
        const current = this.snapshot.signIn;
        const next = startMethod(current, methodId);
        if (next === current) {
          return;
        }
        this.autoStarted = false;
        this.setSignIn(next);
        this.waitForBrowser();
      },
      submitChallenge: (values) => {
        const step = this.snapshot.signIn.step;
        if (step === 'change' || step === 'otp') {
          this.beginProvisioning();
          return;
        }
        const next = afterChallenge(this.snapshot.signIn, values.password ?? '');
        if (next.step === 'provisioning') {
          this.beginProvisioning();
        } else {
          this.setSignIn(next);
        }
      },
      signInBack: () => {
        const current = this.snapshot.signIn;
        if (this.autoStarted && BROWSER_STEPS.includes(current.step)) {
          this.autoStarted = false;
          this.setSignIn(SIGN_IN_START);
        } else if (BROWSER_STEPS.includes(current.step) && current.methods.length > 0) {
          this.setSignIn({ ...current, step: 'methods', serverMessage: null, challenge: null });
        } else {
          this.setSignIn(SIGN_IN_START);
        }
      },
      signInRestart: () => {
        this.autoStarted = false;
        this.setSignIn(SIGN_IN_START);
      },
      continueWithoutServer: () => {
        this.commit({
          session: 'personal-only',
          user: null,
          accounts: DEFAULT_ACCOUNTS.filter((account) => account.kind === 'personal'),
        });
      },
      signOut: () => {
        this.commit({
          session: 'personal-only',
          user: null,
          accounts: this.snapshot.accounts.filter((account) => account.kind === 'personal'),
          signIn: SIGN_IN_START,
        });
      },
      dismissRevoked: () => {
        this.commit({
          revoked: false,
          session: 'personal-only',
          user: null,
          accounts: this.snapshot.accounts.filter((account) => account.kind === 'personal'),
        });
      },
      retryRegistration: () => {
        this.commit({
          accounts: this.snapshot.accounts.map((account) =>
            account.status === 'failed'
              ? { ...account, status: 'registered', registrationFailure: null }
              : account,
          ),
        });
      },
      placeCall: (accountId, target) => {
        this.placeCall(accountId, target);
      },
      answer: (callId) => {
        const incoming = this.snapshot.incoming.find((entry) => entry.id === callId);
        if (incoming === undefined) {
          return;
        }
        const id = this.nextId('call');
        const call = makeCall(id, incoming.party, incoming.accountId, { direction: 'incoming' });
        this.commit({
          incoming: this.snapshot.incoming.filter((entry) => entry.id !== callId),
          calls: [...this.holdTalking(null), call],
          focusedCallId: id,
        });
      },
      decline: (callId) => {
        const incoming = this.snapshot.incoming.find((entry) => entry.id === callId);
        if (incoming === undefined) {
          return;
        }
        this.commit({ incoming: this.snapshot.incoming.filter((entry) => entry.id !== callId) });
      },
      hangUp: (callId) => {
        this.removeCalls([callId]);
      },
      toggleHold: (callId) => {
        const call = this.snapshot.calls.find((entry) => entry.id === callId);
        if (call === undefined) {
          return;
        }
        if (call.phase === 'talking') {
          this.updateCall(callId, (entry) => ({ ...entry, phase: 'held', heldSeconds: 0 }));
        } else if (call.phase === 'held') {
          this.switchTo(callId);
        }
      },
      toggleMute: (callId) => {
        this.updateCall(callId, (call) => ({ ...call, muted: !call.muted }));
      },
      focusCall: (callId) => {
        this.switchTo(callId);
      },
      sendDtmf: (callId, digit) => {
        this.updateCall(callId, (call) => ({ ...call, dtmfSent: call.dtmfSent + digit }));
      },
      transferNow: (callId) => {
        this.removeCalls([callId]);
      },
      transferTalkFirst: (callId, target) => {
        this.startConsult(callId, target);
      },
      completeTransfer: () => {
        const transfer = this.snapshot.transfer;
        if (transfer === null) {
          return;
        }
        this.removeCalls([transfer.originalCallId, transfer.consultCallId]);
      },
      cancelTransfer: () => {
        const transfer = this.snapshot.transfer;
        if (transfer === null) {
          return;
        }
        this.removeCalls([transfer.consultCallId]);
      },
      acceptTransferRequest: (transferId) => {
        const asked = this.snapshot.calls.find((call) => call.transferRequest?.id === transferId);
        if (asked?.transferRequest === undefined || asked.transferRequest === null) {
          return;
        }
        const target = asked.transferRequest.target;
        this.clearTransferRequest(transferId);
        this.placeCall(asked.accountId, { name: null, number: target, extension: null });
      },
      rejectTransferRequest: (transferId) => {
        this.clearTransferRequest(transferId);
      },
      toggleFavourite: (contactId) => {
        this.commit({
          contacts: this.snapshot.contacts.map((entry) =>
            entry.id === contactId ? { ...entry, favourite: !entry.favourite } : entry,
          ),
        });
      },
      clearHistory: () => {
        this.commit({ history: [], newMissedCount: 0 });
      },
      retryDirectory: () => {
        this.commit({ directoryStatus: 'loading' });
        this.schedule(() => {
          this.commit({ directoryStatus: 'ready' });
        }, RESOLVE_MS);
      },
      markHistorySeen: () => {
        if (this.snapshot.newMissedCount !== 0) {
          this.commit({ newMissedCount: 0 });
        }
      },
      setDoNotDisturb: (enabled) => {
        this.commit({ settings: { ...this.snapshot.settings, doNotDisturb: enabled } });
      },
      setAccountRing: (accountId, enabled) => {
        this.commit({
          accounts: this.snapshot.accounts.map((account) =>
            account.id === accountId ? { ...account, ringEnabled: enabled } : account,
          ),
        });
      },
      addPersonalAccount: (draft) => {
        this.addPersonal(draft);
      },
      updatePersonalAccount: (accountId, draft) => {
        this.changePersonal(accountId, draft);
      },
      removeAccount: (accountId) => {
        this.commit({
          accounts: this.snapshot.accounts.filter(
            (account) => !(account.id === accountId && account.kind === 'personal'),
          ),
        });
      },
      setAudioInput: (deviceId) => {
        this.commit({ audio: selectAudio(this.snapshot.audio, 'input', deviceId) });
      },
      setAudioOutput: (deviceId) => {
        this.commit({ audio: selectAudio(this.snapshot.audio, 'output', deviceId) });
      },
      setAudioRinger: (deviceId) => {
        this.commit({ audio: selectAudio(this.snapshot.audio, 'ringer', deviceId) });
      },
      setNoiseReduction: (enabled) => {
        this.commit({ audio: { ...this.snapshot.audio, noiseReduction: enabled } });
      },
      setAutoGain: (enabled) => {
        this.commit({ audio: { ...this.snapshot.audio, autoGain: enabled } });
      },
      playTest: (kind: AudioTest) => {
        this.commit({ audio: { ...this.snapshot.audio, test: kind } });
      },
      checkForUpdates: () => {
        this.commit({ update: { ...this.snapshot.update, status: 'checking' } });
        this.schedule(() => {
          this.commit({ update: { ...this.snapshot.update, status: 'up-to-date' } });
        }, UPDATE_CHECK_MS);
      },
      installUpdate: () => {
        this.commit({ update: { ...this.snapshot.update, status: 'up-to-date' } });
      },
      setTrace: (enabled) => {
        this.commit({ diagnostics: { ...this.snapshot.diagnostics, traceEnabled: enabled } });
      },
      exportDiagnostics: () => {
        const day = new Date(this.snapshot.nowMs);
        const stamp = `${String(day.getFullYear())}-${String(day.getMonth() + 1).padStart(2, '0')}-${String(day.getDate()).padStart(2, '0')}`;
        this.commit({
          diagnostics: {
            ...this.snapshot.diagnostics,
            exportStatus: 'saved',
            lastExport: {
              fileName: `hail-diagnostics-${stamp}.tar`,
              bytes: MOCK_EXPORT_BYTES,
              logsTruncated: false,
            },
          },
        });
      },
      dismissError: () => {
        this.commit({ error: null });
      },
    };
  }

  private createDevControls(): DevControls {
    return {
      scenarios: SCENARIOS,
      signInSteps: SIGN_IN_STEPS,
      applyScenario: (id) => {
        for (const handle of this.timeouts) {
          clearTimeout(handle);
        }
        this.timeouts.clear();
        this.tick = 0;
        this.snapshot = this.finish(buildScenario(id, this.snapshot.devMode));
        this.syncTicker();
        for (const listener of this.listeners) {
          listener();
        }
      },
      jumpToSignInStep: (step) => {
        for (const handle of this.timeouts) {
          clearTimeout(handle);
        }
        this.timeouts.clear();
        this.commit({
          session: 'needs-sign-in',
          user: null,
          accounts: [],
          revoked: false,
          signIn: signInStateFor(step),
        });
        if (step === 'provisioning') {
          this.runProvisioning();
        }
      },
      setDevMode: (enabled) => {
        this.commit({ devMode: enabled });
      },
    };
  }
}

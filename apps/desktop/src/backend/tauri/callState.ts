import type {
  Account,
  AppSnapshot,
  Call,
  CallPhase,
  CallSignalling,
  IncomingCall,
  QualityLevel,
  TransferConsult,
} from '../types';
import type { WireCall } from './callContract';
import type { WireCallStats, WireState } from './contract';

export type CallView = Pick<
  AppSnapshot,
  'nowMs' | 'calls' | 'focusedCallId' | 'incoming' | 'transfer'
>;

const MS_PER_SECOND = 1000;
const GOOD_MOS = 4.0;
const FAIR_MOS = 3.6;

function seconds(fromMs: number, nowMs: number): number {
  return Math.max(0, Math.floor((nowMs - fromMs) / MS_PER_SECOND));
}

function consulting(call: WireCall): boolean {
  return (
    (call.transfer.kind === 'consulting' || call.transfer.kind === 'attended') &&
    call.transfer.consultId !== null
  );
}

function phase(call: WireCall): CallPhase {
  if (call.phase !== 'established') {
    return 'ringing';
  }
  if (call.media === 'held' || call.media === 'hold_pending') {
    return consulting(call) ? 'consult-waiting' : 'held';
  }
  return 'talking';
}

function signalling(call: WireCall): CallSignalling | null {
  if (call.direction !== 'outgoing') {
    return null;
  }
  switch (call.phase) {
    case 'calling':
      return 'calling';
    case 'ringing':
      return 'ringing';
    case 'early_media':
      return 'early-media';
    case 'incoming':
    case 'answering':
    case 'established':
      return null;
  }
}

function quality(stats: WireCallStats | undefined): QualityLevel | null {
  const mos = stats?.estimatedMos ?? null;
  if (mos === null) {
    return null;
  }
  if (mos >= GOOD_MOS) {
    return 'good';
  }
  return mos >= FAIR_MOS ? 'fair' : 'poor';
}

function encrypted(stats: WireCallStats | undefined, account: Account | undefined): boolean {
  const reported = stats?.mediaEncryption ?? null;
  if (reported !== null) {
    return reported !== 'none';
  }
  return account?.encryption === 'required';
}

function transfer(calls: readonly WireCall[]): TransferConsult | null {
  for (const call of calls) {
    const consultId = call.transfer.consultId;
    if (consulting(call) && consultId !== null && calls.some((other) => other.id === consultId)) {
      return { originalCallId: call.id, consultCallId: consultId };
    }
  }
  return null;
}

function focus(previous: AppSnapshot, calls: readonly Call[]): string | null {
  const known = new Set(previous.calls.map((call) => call.id));
  const added = calls.filter((call) => !known.has(call.id));
  const newest = added[added.length - 1];
  if (newest !== undefined) {
    return newest.id;
  }
  const kept = previous.focusedCallId;
  if (kept !== null && calls.some((call) => call.id === kept)) {
    return kept;
  }
  return (calls.find((call) => call.phase === 'talking') ?? calls[0])?.id ?? null;
}

export class CallMirror {
  private readonly heldSinceMs = new Map<string, number>();
  private readonly dtmfSent = new Map<string, string>();

  view(previous: AppSnapshot, wire: WireState, nowMs: number): CallView {
    const accounts = new Map(previous.accounts.map((account) => [account.id, account]));
    const listed = wire.calls
      .filter((call) => call.phase !== 'incoming')
      .toSorted((left, right) => left.line - right.line);
    const calls = listed.map((call) => this.call(call, wire, accounts.get(call.accountId), nowMs));
    this.forget(new Set(listed.map((call) => call.id)));
    return {
      nowMs,
      calls,
      focusedCallId: focus(previous, calls),
      incoming: wire.calls
        .filter((call) => call.phase === 'incoming' && !call.ending)
        .map((call) => incoming(call, wire, accounts.get(call.accountId))),
      transfer: transfer(listed),
    };
  }

  echo(callId: string, digits: string): void {
    this.dtmfSent.set(callId, (this.dtmfSent.get(callId) ?? '') + digits);
  }

  reset(): void {
    this.heldSinceMs.clear();
    this.dtmfSent.clear();
  }

  private call(
    wire: WireCall,
    state: WireState,
    account: Account | undefined,
    nowMs: number,
  ): Call {
    const mapped = phase(wire);
    const stats = state.diagnostics.stats[wire.id];
    return {
      id: wire.id,
      line: wire.line,
      party: { name: wire.displayName, number: wire.peer, extension: null },
      accountId: wire.accountId,
      direction: wire.direction,
      phase: mapped,
      signalling: signalling(wire),
      holdPending: wire.media === 'hold_pending' || wire.media === 'resume_pending',
      remoteHold: wire.remoteHold,
      ending: wire.ending,
      transfer: { kind: wire.transfer.kind, stage: wire.transfer.stage },
      transferRequest: wire.transferRequest,
      elapsedSeconds: wire.answeredAtMs === null ? 0 : seconds(wire.answeredAtMs, nowMs),
      heldSeconds: this.held(wire.id, mapped, nowMs),
      muted: wire.muted,
      encrypted: encrypted(stats, account),
      quality: quality(stats),
      reconnecting: false,
      dtmfSent: this.dtmfSent.get(wire.id) ?? '',
    };
  }

  private held(callId: string, mapped: CallPhase, nowMs: number): number {
    if (mapped !== 'held' && mapped !== 'consult-waiting') {
      this.heldSinceMs.delete(callId);
      return 0;
    }
    const since = this.heldSinceMs.get(callId) ?? nowMs;
    this.heldSinceMs.set(callId, since);
    return seconds(since, nowMs);
  }

  private forget(present: ReadonlySet<string>): void {
    for (const id of [...this.heldSinceMs.keys(), ...this.dtmfSent.keys()]) {
      if (!present.has(id)) {
        this.heldSinceMs.delete(id);
        this.dtmfSent.delete(id);
      }
    }
  }
}

function incoming(call: WireCall, wire: WireState, account: Account | undefined): IncomingCall {
  return {
    id: call.id,
    party: { name: call.displayName, number: call.peer, extension: null },
    accountId: call.accountId,
    accountLabel: account?.label ?? '',
    waiting: wire.calls.some((other) => other.id !== call.id),
  };
}

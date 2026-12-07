import { invoke } from '@tauri-apps/api/core';
import type { AppSnapshot, BackendActions, BackendError } from '../types';
import { MAX_DTMF_DIGITS } from './callContract';
import type {
  CallConsultArgs,
  CallDialArgs,
  CallDndArgs,
  CallDtmfArgs,
  CallMuteArgs,
  CallRefArgs,
  CallTransferArgs,
  CallTransferRequestArgs,
  WireCall,
} from './callContract';
import { parseCommandError } from './contract';
import type { CommandErrorCode, RequestCommand } from './contract';

export type CallActionName =
  | 'placeCall'
  | 'answer'
  | 'decline'
  | 'hangUp'
  | 'toggleHold'
  | 'toggleMute'
  | 'focusCall'
  | 'sendDtmf'
  | 'transferNow'
  | 'transferTalkFirst'
  | 'completeTransfer'
  | 'cancelTransfer'
  | 'acceptTransferRequest'
  | 'rejectTransferRequest'
  | 'setDoNotDisturb';

export type CallActions = Pick<BackendActions, CallActionName>;

export interface CallHost {
  snapshot(): AppSnapshot;
  calls(): readonly WireCall[];
  report(error: BackendError): void;
  focus(callId: string): void;
  echo(callId: string, digits: string): void;
}

type CallArgs =
  | CallRefArgs
  | CallDialArgs
  | CallDndArgs
  | CallDtmfArgs
  | CallMuteArgs
  | CallTransferArgs
  | CallTransferRequestArgs
  | CallConsultArgs;

const TARGET_COMMANDS: readonly RequestCommand[] = [
  'call_dial',
  'call_transfer_blind',
  'call_consult_start',
];
const SILENT_REFUSALS: readonly CommandErrorCode[] = ['cancelled', 'busy'];

const KEYPAD = /^[0-9*#A-D]$/;

export class CallCommands {
  readonly actions: CallActions;
  private readonly host: CallHost;
  private readonly pending = new Set<string>();
  private readonly queuedDigits = new Map<string, string>();
  private epoch = 0;

  constructor(host: CallHost) {
    this.host = host;
    this.actions = {
      placeCall: (accountId, target) => {
        this.dial(accountId, target.number);
      },
      answer: (callId) => {
        this.once(`ring:${callId}`, 'call_answer', { callId });
      },
      decline: (callId) => {
        this.once(`ring:${callId}`, 'call_decline', { callId });
      },
      hangUp: (callId) => {
        this.once(`hangup:${callId}`, 'call_hangup', { callId });
      },
      toggleHold: (callId) => {
        this.hold(callId);
      },
      toggleMute: (callId) => {
        const call = this.call(callId);
        if (call !== undefined) {
          this.once(`mute:${callId}`, 'call_set_mute', { callId, muted: !call.muted });
        }
      },
      focusCall: (callId) => {
        this.host.focus(callId);
      },
      sendDtmf: (callId, digit) => {
        this.dtmf(callId, digit);
      },
      transferNow: (callId, target) => {
        this.once(`transfer:${callId}`, 'call_transfer_blind', { callId, target: target.number });
      },
      transferTalkFirst: (callId, target) => {
        const call = this.call(callId);
        if (call !== undefined) {
          this.once(`transfer:${callId}`, 'call_consult_start', {
            callId,
            accountId: call.accountId,
            target: target.number,
          });
        }
      },
      completeTransfer: () => {
        this.consult('call_transfer_complete');
      },
      cancelTransfer: () => {
        this.consult('call_consult_cancel');
      },
      acceptTransferRequest: (transferId) => {
        this.once(`request:${transferId}`, 'call_transfer_request_accept', { transferId });
      },
      rejectTransferRequest: (transferId) => {
        this.once(`request:${transferId}`, 'call_transfer_request_reject', { transferId });
      },
      setDoNotDisturb: (enabled) => {
        this.once('dnd', 'call_set_dnd', { enabled });
      },
    };
  }

  reset(): void {
    this.epoch += 1;
    this.pending.clear();
    this.queuedDigits.clear();
  }

  private call(callId: string): WireCall | undefined {
    return this.host.calls().find((call) => call.id === callId);
  }

  private dial(accountId: string, target: string): void {
    const account = this.host.snapshot().accounts.find((entry) => entry.id === accountId);
    if (account?.status !== 'registered') {
      this.host.report({ code: 'account-unavailable', detail: null });
      return;
    }
    this.once('dial', 'call_dial', { accountId, target });
  }

  private hold(callId: string): void {
    const call = this.call(callId);
    if (call?.media === 'live') {
      this.once(`hold:${callId}`, 'call_hold', { callId });
    } else if (call?.media === 'held') {
      this.once(`hold:${callId}`, 'call_resume', { callId });
    }
  }

  private consult(command: RequestCommand): void {
    const transfer = this.host.snapshot().transfer;
    if (transfer !== null) {
      const callId = transfer.originalCallId;
      this.once(`consult:${callId}`, command, { callId });
    }
  }

  private dtmf(callId: string, digit: string): void {
    if (!KEYPAD.test(digit)) {
      return;
    }
    const key = `dtmf:${callId}`;
    if (!this.pending.has(key)) {
      this.sendDigits(key, callId, digit);
      return;
    }
    const queued = this.queuedDigits.get(callId) ?? '';
    if (queued.length < MAX_DTMF_DIGITS) {
      this.queuedDigits.set(callId, queued + digit);
    }
  }

  private sendDigits(key: string, callId: string, digits: string): void {
    this.once(key, 'call_dtmf', { callId, digits }, (sent) => {
      if (sent) {
        this.host.echo(callId, digits);
      }
      const queued = this.queuedDigits.get(callId);
      this.queuedDigits.delete(callId);
      if (sent && queued !== undefined) {
        this.sendDigits(key, callId, queued);
      }
    });
  }

  private once(
    key: string,
    command: RequestCommand,
    args: CallArgs,
    settled?: (sent: boolean) => void,
  ): void {
    if (this.pending.has(key)) {
      return;
    }
    this.pending.add(key);
    const epoch = this.epoch;
    const finish = (sent: boolean) => {
      if (epoch !== this.epoch) {
        return;
      }
      this.pending.delete(key);
      settled?.(sent);
    };
    invoke<unknown>(command, { ...args }).then(
      () => {
        finish(true);
      },
      (error: unknown) => {
        if (epoch === this.epoch) {
          this.refused(command, error);
        }
        finish(false);
      },
    );
  }

  private refused(command: RequestCommand, error: unknown): void {
    const code = parseCommandError(error) ?? 'failed';
    if (SILENT_REFUSALS.includes(code)) {
      return;
    }
    if (code === 'invalid_argument' && TARGET_COMMANDS.includes(command)) {
      this.host.report({ code: 'invalid-target', detail: null });
      return;
    }
    this.host.report({ code: 'command-failed', detail: code });
  }
}

export const MAX_DTMF_DIGITS = 32;

export type WireCallDirection = 'incoming' | 'outgoing';

export type WireCallPhase =
  'incoming' | 'answering' | 'calling' | 'ringing' | 'early_media' | 'established';

export type WireCallMedia = 'live' | 'hold_pending' | 'held' | 'resume_pending';

export type WireTransferKind = 'none' | 'blind' | 'consulting' | 'attended';

export type WireTransferStage = 'requested' | 'trying' | 'ringing' | 'succeeded';

export interface WireTransfer {
  readonly kind: WireTransferKind;
  readonly stage: WireTransferStage | null;
  readonly consultId: string | null;
}

export interface WireTransferRequest {
  readonly id: string;
  readonly target: string;
}

export interface WireCall {
  readonly id: string;
  readonly line: number;
  readonly accountId: string;
  readonly direction: WireCallDirection;
  readonly peer: string;
  readonly displayName: string | null;
  readonly phase: WireCallPhase;
  readonly media: WireCallMedia;
  readonly remoteHold: boolean;
  readonly muted: boolean;
  readonly ending: boolean;
  readonly startedAtMs: number;
  readonly answeredAtMs: number | null;
  readonly transfer: WireTransfer;
  readonly consultFor: string | null;
  readonly transferRequest: WireTransferRequest | null;
}

export type WireCallFailureReason =
  'rejected' | 'busy' | 'no_answer' | 'failed' | 'network' | 'other';

export interface WireCallFailure {
  readonly seq: number;
  readonly peer: string;
  readonly accountId: string;
  readonly reason: WireCallFailureReason;
  readonly status: number | null;
}

export interface CallRefArgs {
  readonly callId: string;
}

export interface CallDialArgs {
  readonly accountId: string;
  readonly target: string;
}

export interface CallMuteArgs {
  readonly callId: string;
  readonly muted: boolean;
}

export interface CallDtmfArgs {
  readonly callId: string;
  readonly digits: string;
}

export interface CallTransferArgs {
  readonly callId: string;
  readonly target: string;
}

export interface CallTransferRequestArgs {
  readonly transferId: string;
}

export interface CallConsultArgs {
  readonly callId: string;
  readonly accountId: string;
  readonly target: string;
}

export interface CallDndArgs {
  readonly enabled: boolean;
}

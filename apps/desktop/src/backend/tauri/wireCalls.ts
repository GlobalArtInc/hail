import type {
  WireCall,
  WireCallDirection,
  WireCallFailure,
  WireCallFailureReason,
  WireCallMedia,
  WireCallPhase,
  WireTransfer,
  WireTransferKind,
  WireTransferRequest,
  WireTransferStage,
} from './callContract';
import { count, fail, fields, flag, list, nullable, oneOf, text } from './parse';

const MAX_CALL_ID_DIGITS = 20;
const MIN_FAILURE_STATUS = 300;
const MAX_FAILURE_STATUS = 699;

const direction = oneOf<WireCallDirection>(['incoming', 'outgoing']);
const phase = oneOf<WireCallPhase>([
  'incoming',
  'answering',
  'calling',
  'ringing',
  'early_media',
  'established',
]);
const media = oneOf<WireCallMedia>(['live', 'hold_pending', 'held', 'resume_pending']);
const transferKind = oneOf<WireTransferKind>(['none', 'blind', 'consulting', 'attended']);
const transferStage = oneOf<WireTransferStage>(['requested', 'trying', 'ringing', 'succeeded']);

const failureReason = oneOf<WireCallFailureReason>([
  'rejected',
  'busy',
  'no_answer',
  'failed',
  'network',
  'other',
]);

function failureStatus(value: unknown): number {
  const status = count(value);
  return status >= MIN_FAILURE_STATUS && status <= MAX_FAILURE_STATUS ? status : fail();
}

export function callId(value: unknown): string {
  const id = text(value);
  return id.length <= MAX_CALL_ID_DIGITS && /^[0-9]+$/.test(id) ? id : fail();
}

function transfer(value: unknown): WireTransfer {
  const source = fields(value);
  return {
    kind: transferKind(source.kind),
    stage: nullable(transferStage)(source.stage),
    consultId: nullable(callId)(source.consultId),
  };
}

function transferRequest(value: unknown): WireTransferRequest {
  const source = fields(value);
  return { id: callId(source.id), target: text(source.target) };
}

function call(value: unknown): WireCall {
  const source = fields(value);
  return {
    id: callId(source.id),
    line: count(source.line),
    accountId: text(source.accountId),
    direction: direction(source.direction),
    peer: text(source.peer),
    displayName: nullable(text)(source.displayName),
    phase: phase(source.phase),
    media: media(source.media),
    remoteHold: flag(source.remoteHold),
    muted: flag(source.muted),
    ending: flag(source.ending),
    startedAtMs: count(source.startedAtMs),
    answeredAtMs: nullable(count)(source.answeredAtMs),
    transfer: transfer(source.transfer),
    consultFor: nullable(callId)(source.consultFor),
    transferRequest: nullable(transferRequest)(source.transferRequest),
  };
}

export const calls = list(call);

function callFailure(value: unknown): WireCallFailure {
  const source = fields(value);
  return {
    seq: count(source.seq),
    peer: text(source.peer),
    accountId: text(source.accountId),
    reason: failureReason(source.reason),
    status: nullable(failureStatus)(source.status),
  };
}

export function lastCallFailure(value: unknown): WireCallFailure | null {
  return value === undefined ? null : nullable(callFailure)(value);
}

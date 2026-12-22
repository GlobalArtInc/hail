import type { CoreStatus } from '../types';
import type {
  CoreStatusPayload,
  IncomingCallPayload,
  IncomingMessage,
  SecretBackend,
  StreamMessage,
  WireAccount,
  WireAccountKind,
  WireAccountStatus,
  WireAudio,
  WireChallenge,
  WireChoiceOption,
  WireDevice,
  WireField,
  WireFieldKind,
  WireHistory,
  WireManualDetails,
  WireManualPolicy,
  WireRegistrationFailure,
  WireRegistrationReason,
  WireMethod,
  WireMethodKind,
  WireRole,
  WireSecretStore,
  WireServer,
  WireSession,
  WireSessionKind,
  WireSignIn,
  WireSignInFailure,
  WireSignInStep,
  WireSrtp,
  WireState,
  WireStepError,
  WireTransport,
  WireUser,
} from './contract';
import { MAX_RETRY_AFTER_SECS } from './contract';
import {
  count,
  fail,
  fields,
  flag,
  guarded,
  isFields,
  list,
  nullable,
  oneOf,
  optional,
  text,
} from './parse';
import type { Parse } from './parse';
import { callId, calls, lastCallFailure } from './wireCalls';
import { diagnostics } from './wireDiagnostics';

function retrySeconds(value: unknown): number | null {
  if (value === undefined) {
    return null;
  }
  return typeof value === 'number' &&
    Number.isSafeInteger(value) &&
    value >= 1 &&
    value <= MAX_RETRY_AFTER_SECS
    ? value
    : fail();
}

const coreStatus = oneOf<CoreStatus>(['stopped', 'starting', 'running', 'failed']);
const secretBackend = oneOf<SecretBackend>([
  'data_protection_keychain',
  'secret_service',
  'login_keychain',
  'memory',
  'ephemeral',
]);
const sessionKind = oneOf<WireSessionKind>(['none', 'signed_in', 'personal_only']);
const signInStep = oneOf<WireSignInStep>([
  'address',
  'resolving',
  'methods',
  'challenge',
  'browser',
  'provisioning',
  'failed',
]);
const methodKind = oneOf<WireMethodKind>(['challenge', 'browser', 'unsupported']);
const fieldKind = oneOf<WireFieldKind>(['text', 'secret', 'otp', 'choice']);
const signInFailure = oneOf<WireSignInFailure>([
  'not_found',
  'tls',
  'offline',
  'needs_update',
  'unavailable',
  'rejected',
  'timed_out',
]);
const accountKind = oneOf<WireAccountKind>(['provisioned', 'manual']);
const accountStatus = oneOf<WireAccountStatus>([
  'registered',
  'registering',
  'failed',
  'waiting_network',
  'off_by_policy',
]);
const REGISTRATION_REASONS: readonly WireRegistrationReason[] = [
  'credentials',
  'forbidden',
  'limit',
  'not_found',
  'tls',
  'server',
  'other',
];
const transport = oneOf<WireTransport>(['auto', 'udp', 'tcp', 'tls']);
const srtp = oneOf<WireSrtp>(['off', 'optional', 'required']);
const manualPolicy = oneOf<WireManualPolicy>(['allow', 'deny', 'allow_domains', 'view_only']);

function core(value: unknown): CoreStatusPayload {
  const source = fields(value);
  return { status: coreStatus(source.status), dataDirReady: flag(source.dataDirReady) };
}

function secretStore(value: unknown): WireSecretStore {
  const source = fields(value);
  return { backend: secretBackend(source.backend), reason: nullable(text)(source.reason) };
}

function server(value: unknown): WireServer {
  const source = fields(value);
  return { domain: text(source.domain), name: text(source.name), devMode: flag(source.devMode) };
}

function session(value: unknown): WireSession {
  const source = fields(value);
  return {
    kind: sessionKind(source.kind),
    revoked: flag(source.revoked),
    server: nullable(server)(source.server),
    reachable: flag(source.reachable),
  };
}

function user(value: unknown): WireUser | null {
  if (value === undefined) {
    return null;
  }
  return nullable((entry: unknown): WireUser => {
    const source = fields(entry);
    return {
      name: text(source.name),
      email: text(source.email),
      id: optional(text)(source.id),
      avatar: optional(text)(source.avatar),
    };
  })(value);
}

function method(value: unknown): WireMethod {
  const source = fields(value);
  return { id: text(source.id), label: text(source.label), kind: methodKind(source.kind) };
}

function choiceOption(value: unknown): WireChoiceOption {
  const source = fields(value);
  return { value: text(source.value), label: text(source.label) };
}

function field(value: unknown): WireField {
  const source = fields(value);
  return {
    name: text(source.name),
    label: text(source.label),
    kind: fieldKind(source.kind),
    required: flag(source.required),
    options: nullable(list(choiceOption))(source.options),
  };
}

function stepError(value: unknown): WireStepError {
  const source = fields(value);
  return { code: text(source.code), message: text(source.message) };
}

function challenge(value: unknown): WireChallenge {
  const source = fields(value);
  return {
    stepId: text(source.stepId),
    message: nullable(text)(source.message),
    error: nullable(stepError)(source.error),
    fields: list(field)(source.fields),
  };
}

function signIn(value: unknown): WireSignIn {
  const source = fields(value);
  return {
    step: signInStep(source.step),
    address: text(source.address),
    domain: nullable(text)(source.domain),
    organisation: nullable(text)(source.organisation),
    methods: list(method)(source.methods),
    challenge: nullable(challenge)(source.challenge),
    failure: nullable(signInFailure)(source.failure),
    requiredVersion: nullable(text)(source.requiredVersion),
    busy: flag(source.busy),
    retryAfterSecs: retrySeconds(source.retryAfterSecs),
  };
}

function manualDetails(value: unknown): WireManualDetails {
  const source = fields(value);
  return {
    displayName: nullable(text)(source.displayName),
    username: text(source.username),
    authUser: nullable(text)(source.authUser),
    domain: text(source.domain),
    port: nullable(count)(source.port),
    transport: transport(source.transport),
    srtp: srtp(source.srtp),
  };
}

function optionalText(value: unknown): string | null {
  return typeof value === 'string' ? value : null;
}

function optionalStatus(value: unknown): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) ? value : null;
}

function registrationReason(value: unknown): WireRegistrationReason {
  return REGISTRATION_REASONS.find((reason) => reason === value) ?? 'other';
}

function registrationFailure(value: unknown): WireRegistrationFailure | null {
  if (!isFields(value)) {
    return null;
  }
  const source = value;
  return {
    reason: registrationReason(source.reason),
    status: optionalStatus(source.status),
    text: optionalText(source.text),
  };
}

function account(value: unknown): WireAccount {
  const source = fields(value);
  return {
    id: text(source.id),
    kind: accountKind(source.kind),
    label: text(source.label),
    address: text(source.address),
    authUser: nullable(text)(source.authUser),
    locked: flag(source.locked),
    status: accountStatus(source.status),
    registrationFailure: registrationFailure(source.registrationFailure),
    manual: nullable(manualDetails)(source.manual),
  };
}

function device(value: unknown): WireDevice {
  const source = fields(value);
  return { id: text(source.id), name: text(source.name) };
}

function role(value: unknown): WireRole {
  const source = fields(value);
  return { choice: text(source.choice), active: nullable(text)(source.active) };
}

function audio(value: unknown): WireAudio {
  const source = fields(value);
  return {
    available: flag(source.available),
    inputs: list(device)(source.inputs),
    outputs: list(device)(source.outputs),
    capture: role(source.capture),
    playback: role(source.playback),
    ring: role(source.ring),
  };
}

function history(value: unknown): WireHistory {
  const source = fields(value);
  return { rev: count(source.rev), seenUntilMs: count(source.seenUntilMs) };
}

function state(value: unknown): WireState {
  const source = fields(value);
  return {
    core: core(source.core),
    secretStore: secretStore(source.secretStore),
    session: session(source.session),
    user: user(source.user),
    signIn: signIn(source.signIn),
    accounts: list(account)(source.accounts),
    manualPolicy: manualPolicy(source.manualPolicy),
    calls: calls(source.calls),
    lastCallFailure: lastCallFailure(source.lastCallFailure),
    doNotDisturb: flag(source.doNotDisturb),
    audio: audio(source.audio),
    diagnostics: diagnostics(source.diagnostics),
    history: history(source.history),
  };
}

const SLICES: ReadonlyMap<string, Parse<Partial<WireState>>> = new Map<
  string,
  Parse<Partial<WireState>>
>([
  ['core', (value) => ({ core: core(value) })],
  ['secretStore', (value) => ({ secretStore: secretStore(value) })],
  ['session', (value) => ({ session: session(value) })],
  ['user', (value) => ({ user: user(value) })],
  ['signIn', (value) => ({ signIn: signIn(value) })],
  ['accounts', (value) => ({ accounts: list(account)(value) })],
  ['manualPolicy', (value) => ({ manualPolicy: manualPolicy(value) })],
  ['calls', (value) => ({ calls: calls(value) })],
  ['lastCallFailure', (value) => ({ lastCallFailure: lastCallFailure(value) })],
  ['doNotDisturb', (value) => ({ doNotDisturb: flag(value) })],
  ['audio', (value) => ({ audio: audio(value) })],
  ['diagnostics', (value) => ({ diagnostics: diagnostics(value) })],
  ['history', (value) => ({ history: history(value) })],
]);

function message(value: unknown): StreamMessage {
  const source = fields(value);
  const rev = count(source.rev);
  switch (source.type) {
    case 'snapshot':
      return { type: 'snapshot', rev, state: state(source.state) };
    case 'slice': {
      const parse = SLICES.get(text(source.slice));
      return { type: 'slice', rev, patch: parse === undefined ? {} : parse(source.value) };
    }
    case 'notice':
      fields(source.notice);
      return { type: 'notice', rev };
    default:
      return fail();
  }
}

function incomingCall(value: unknown): IncomingCallPayload {
  const source = fields(value);
  return {
    callId: callId(source.callId),
    name: nullable(text)(source.name),
    number: text(source.number),
    accountLabel: text(source.accountLabel),
    waiting: flag(source.waiting),
  };
}

function incoming(value: unknown): IncomingMessage {
  const source = fields(value);
  if (source.type !== 'incoming') {
    fail();
  }
  return { type: 'incoming', rev: count(source.rev), calls: list(incomingCall)(source.calls) };
}

export function parseStreamMessage(value: unknown): StreamMessage | null {
  return guarded(message, value);
}

export function parseIncomingMessage(value: unknown): IncomingMessage | null {
  return guarded(incoming, value);
}

export { count, fields, flag, guarded, list, nullable, oneOf, optional, text };
export type { Parse };

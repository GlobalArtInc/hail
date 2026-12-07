import type { CoreStatus } from '../types';
import type {
  CoreStatusPayload,
  DiagnosticsExportPayload,
  IncomingCallPayload,
  IncomingMessage,
  SecretBackend,
  StreamMessage,
  WireAccount,
  WireAccountKind,
  WireAccountStatus,
  WireAudio,
  WireCallStats,
  WireChallenge,
  WireChoiceOption,
  WireDevice,
  WireDiagnostics,
  WireField,
  WireFieldKind,
  WireHistory,
  WireManualDetails,
  WireManualPolicy,
  WireMediaEncryption,
  WireMediaPath,
  WireMethod,
  WireMethodKind,
  WireRole,
  WireSecretStore,
  WireServer,
  WireSession,
  WireSessionKind,
  WireSignIn,
  WireSignalling,
  WireSignInFailure,
  WireSignInStep,
  WireSrtp,
  WireState,
  WireStepError,
  WireTrace,
  WireTransport,
} from './contract';

type Parse<T> = (value: unknown) => T;
type Fields = Readonly<Record<string, unknown>>;

class WireError extends Error {}

function fail(): never {
  throw new WireError('unexpected value in a stream message');
}

function isFields(value: unknown): value is Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function fields(value: unknown): Fields {
  return isFields(value) ? value : fail();
}

function isList(value: unknown): value is readonly unknown[] {
  return Array.isArray(value);
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : fail();
}

function flag(value: unknown): boolean {
  return typeof value === 'boolean' ? value : fail();
}

function count(value: unknown): number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : fail();
}

function real(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fail();
}

function nullable<T>(parse: Parse<T>): Parse<T | null> {
  return (value) => (value === null ? null : parse(value));
}

function list<T>(parse: Parse<T>): Parse<readonly T[]> {
  return (value) => (isList(value) ? value.map((item) => parse(item)) : fail());
}

function oneOf<T extends string>(options: readonly T[]): Parse<T> {
  return (value) => options.find((option) => option === value) ?? fail();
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
]);
const accountKind = oneOf<WireAccountKind>(['provisioned', 'manual']);
const accountStatus = oneOf<WireAccountStatus>([
  'registered',
  'registering',
  'failed',
  'waiting_network',
  'off_by_policy',
]);
const transport = oneOf<WireTransport>(['auto', 'udp', 'tcp', 'tls']);
const srtp = oneOf<WireSrtp>(['off', 'optional', 'required']);
const manualPolicy = oneOf<WireManualPolicy>(['allow', 'deny', 'allow_domains']);
const mediaPath = oneOf<WireMediaPath>(['direct', 'relayed']);
const signalling = oneOf<WireSignalling>(['tls', 'unencrypted']);
const mediaEncryption = oneOf<WireMediaEncryption>(['none', 'sdes_srtp', 'dtls_srtp']);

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

function trace(value: unknown): WireTrace {
  const source = fields(value);
  return { on: flag(source.on), expiresAtMs: nullable(count)(source.expiresAtMs) };
}

function callStats(value: unknown): WireCallStats {
  const source = fields(value);
  return {
    codec: nullable(text)(source.codec),
    packetsSent: nullable(count)(source.packetsSent),
    packetsReceived: nullable(count)(source.packetsReceived),
    packetsLost: nullable(count)(source.packetsLost),
    lossPercent: nullable(real)(source.lossPercent),
    jitterMs: nullable(real)(source.jitterMs),
    roundTripMs: nullable(real)(source.roundTripMs),
    estimatedMos: nullable(real)(source.estimatedMos),
    mediaPath: nullable(mediaPath)(source.mediaPath),
    signalling: nullable(signalling)(source.signalling),
    mediaEncryption: nullable(mediaEncryption)(source.mediaEncryption),
    localAddress: nullable(text)(source.localAddress),
    remoteAddress: nullable(text)(source.remoteAddress),
  };
}

function statsByCall(value: unknown): Readonly<Record<string, WireCallStats>> {
  return Object.fromEntries(
    Object.entries(fields(value)).map(([callId, stats]) => [callId, callStats(stats)]),
  );
}

function diagnostics(value: unknown): WireDiagnostics {
  const source = fields(value);
  return { trace: trace(source.trace), stats: statsByCall(source.stats) };
}

function exportResult(value: unknown): DiagnosticsExportPayload {
  const source = fields(value);
  if (Object.keys(source).length !== 3) {
    fail();
  }
  return {
    fileName: text(source.fileName),
    bytes: count(source.bytes),
    logsTruncated: flag(source.logsTruncated),
  };
}

function history(value: unknown): WireHistory {
  const source = fields(value);
  return { rev: count(source.rev), seenUntilMs: count(source.seenUntilMs) };
}

function calls(value: unknown): readonly unknown[] {
  return isList(value) ? value : fail();
}

function state(value: unknown): WireState {
  const source = fields(value);
  return {
    core: core(source.core),
    secretStore: secretStore(source.secretStore),
    session: session(source.session),
    signIn: signIn(source.signIn),
    accounts: list(account)(source.accounts),
    manualPolicy: manualPolicy(source.manualPolicy),
    calls: calls(source.calls),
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
  ['signIn', (value) => ({ signIn: signIn(value) })],
  ['accounts', (value) => ({ accounts: list(account)(value) })],
  ['manualPolicy', (value) => ({ manualPolicy: manualPolicy(value) })],
  ['calls', (value) => ({ calls: calls(value) })],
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
    callId: text(source.callId),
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

function guarded<T>(parse: Parse<T>, value: unknown): T | null {
  try {
    return parse(value);
  } catch (error) {
    if (error instanceof WireError) {
      return null;
    }
    throw error;
  }
}

export function parseStreamMessage(value: unknown): StreamMessage | null {
  return guarded(message, value);
}

export function parseIncomingMessage(value: unknown): IncomingMessage | null {
  return guarded(incoming, value);
}

export function parseExportResult(value: unknown): DiagnosticsExportPayload | null {
  return guarded(exportResult, value);
}

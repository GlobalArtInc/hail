import type { CoreStatus, SecretStoreBackend } from '../types';
import type { WireCall, WireCallFailure } from './callContract';

export const CORE_START_COMMAND = 'core_start';
export const CORE_STATUS_COMMAND = 'core_status';
export const STATE_SUBSCRIBE_COMMAND = 'state_subscribe';
export const INCOMING_SUBSCRIBE_COMMAND = 'incoming_subscribe';
export const TRAY_SET_STATE_COMMAND = 'tray_set_state';
export const WINDOW_HIDE_INCOMING_COMMAND = 'window_hide_incoming';
export const DIALER_TAKE_PREFILL_COMMAND = 'dialer_take_prefill';
export const DIALER_PREFILL_EVENT_NAME = 'hail://dialer-prefill';
export const MAX_DIAL_LINK_LENGTH = 512;

export const REQUEST_COMMANDS = [
  'signin_discover',
  'signin_choose_method',
  'signin_answer',
  'signin_back',
  'signin_cancel',
  'signin_restart',
  'signin_skip',
  'session_sign_out',
  'session_ack_revoked',
  'accounts_retry',
  'manual_create',
  'manual_update',
  'manual_delete',
  'call_dial',
  'call_answer',
  'call_decline',
  'call_hangup',
  'call_hold',
  'call_resume',
  'call_set_mute',
  'call_dtmf',
  'call_transfer_blind',
  'call_consult_start',
  'call_transfer_complete',
  'call_consult_cancel',
  'call_transfer_request_accept',
  'call_transfer_request_reject',
  'call_set_dnd',
  'audio_select',
  'diagnostics_export',
  'history_page',
  'history_delete',
  'history_clear',
  'history_mark_seen',
  'directory_search',
] as const;

export type RequestCommand = (typeof REQUEST_COMMANDS)[number];

export const DIAGNOSTICS_EXPORT_COMMAND = 'diagnostics_export' satisfies RequestCommand;

export const MAIN_WINDOW_LABEL = 'main';
export const INCOMING_WINDOW_LABEL = 'incoming';

export type TrayState = 'registered' | 'unregistered' | 'offline' | 'update';

export type CommandErrorCode =
  | 'failed'
  | 'stopping'
  | 'invalid_argument'
  | 'forbidden'
  | 'busy'
  | 'not_found'
  | 'refused'
  | 'not_signed_in'
  | 'unavailable'
  | 'already_exists'
  | 'cancelled';

export interface CoreStatusPayload {
  readonly status: CoreStatus;
  readonly dataDirReady: boolean;
}

export type DialPrefillKind = 'number' | 'sip';

export interface DialPrefillPayload {
  readonly kind: DialPrefillKind;
  readonly target: string;
  readonly display: string;
}

export type SecretBackend = SecretStoreBackend;

export interface WireSecretStore {
  readonly backend: SecretBackend;
  readonly reason: string | null;
}

export type WireSessionKind = 'none' | 'signed_in' | 'personal_only';

export interface WireServer {
  readonly domain: string;
  readonly name: string;
  readonly devMode: boolean;
}

export interface WireSession {
  readonly kind: WireSessionKind;
  readonly revoked: boolean;
  readonly server: WireServer | null;
  readonly reachable: boolean;
}

export interface WireUser {
  readonly name: string;
  readonly email: string;
  readonly id: string | null;
  readonly avatar: string | null;
}

export type WireSignInStep =
  'address' | 'resolving' | 'methods' | 'challenge' | 'browser' | 'provisioning' | 'failed';

export type WireMethodKind = 'challenge' | 'browser' | 'unsupported';

export interface WireMethod {
  readonly id: string;
  readonly label: string;
  readonly kind: WireMethodKind;
}

export type WireFieldKind = 'text' | 'secret' | 'otp' | 'choice';

export interface WireChoiceOption {
  readonly value: string;
  readonly label: string;
}

export interface WireField {
  readonly name: string;
  readonly label: string;
  readonly kind: WireFieldKind;
  readonly required: boolean;
  readonly options: readonly WireChoiceOption[] | null;
}

export interface WireStepError {
  readonly code: string;
  readonly message: string;
}

export interface WireChallenge {
  readonly stepId: string;
  readonly message: string | null;
  readonly error: WireStepError | null;
  readonly fields: readonly WireField[];
}

export type WireSignInFailure =
  'not_found' | 'tls' | 'offline' | 'needs_update' | 'unavailable' | 'rejected' | 'timed_out';

export const MAX_RETRY_AFTER_SECS = 300;

export interface WireSignIn {
  readonly step: WireSignInStep;
  readonly address: string;
  readonly domain: string | null;
  readonly organisation: string | null;
  readonly methods: readonly WireMethod[];
  readonly challenge: WireChallenge | null;
  readonly failure: WireSignInFailure | null;
  readonly requiredVersion: string | null;
  readonly busy: boolean;
  readonly retryAfterSecs: number | null;
}

export type WireAccountKind = 'provisioned' | 'manual';

export type WireAccountStatus =
  'registered' | 'registering' | 'failed' | 'waiting_network' | 'off_by_policy';

export type WireTransport = 'auto' | 'udp' | 'tcp' | 'tls';
export type WireSrtp = 'off' | 'optional' | 'required';

export interface WireManualDetails {
  readonly displayName: string | null;
  readonly username: string;
  readonly authUser: string | null;
  readonly domain: string;
  readonly port: number | null;
  readonly transport: WireTransport;
  readonly srtp: WireSrtp;
}

export type WireRegistrationReason =
  'credentials' | 'forbidden' | 'limit' | 'not_found' | 'tls' | 'server' | 'other';

export interface WireRegistrationFailure {
  readonly reason: WireRegistrationReason;
  readonly status: number | null;
  readonly text: string | null;
}

export interface WireAccount {
  readonly id: string;
  readonly kind: WireAccountKind;
  readonly label: string;
  readonly address: string;
  readonly authUser: string | null;
  readonly locked: boolean;
  readonly status: WireAccountStatus;
  readonly registrationFailure?: WireRegistrationFailure | null;
  readonly manual: WireManualDetails | null;
}

export type WireManualPolicy = 'allow' | 'deny' | 'allow_domains' | 'view_only';

export interface WireDevice {
  readonly id: string;
  readonly name: string;
}

export interface WireRole {
  readonly choice: string;
  readonly active: string | null;
}

export interface WireAudio {
  readonly available: boolean;
  readonly inputs: readonly WireDevice[];
  readonly outputs: readonly WireDevice[];
  readonly capture: WireRole;
  readonly playback: WireRole;
  readonly ring: WireRole;
}

export interface WireTrace {
  readonly on: boolean;
  readonly expiresAtMs: number | null;
}

export type WireMediaPath = 'direct' | 'relayed';

export type WireSignalling = 'tls' | 'unencrypted';

export type WireMediaEncryption = 'none' | 'sdes_srtp' | 'dtls_srtp';

export interface WireCallStats {
  readonly codec: string | null;
  readonly packetsSent: number | null;
  readonly packetsReceived: number | null;
  readonly packetsLost: number | null;
  readonly lossPercent: number | null;
  readonly jitterMs: number | null;
  readonly roundTripMs: number | null;
  readonly estimatedMos: number | null;
  readonly mediaPath: WireMediaPath | null;
  readonly signalling: WireSignalling | null;
  readonly mediaEncryption: WireMediaEncryption | null;
  readonly localAddress: string | null;
  readonly remoteAddress: string | null;
}

export interface WireDiagnostics {
  readonly trace: WireTrace;
  readonly stats: Readonly<Record<string, WireCallStats>>;
}

export interface DiagnosticsExportPayload {
  readonly fileName: string;
  readonly bytes: number;
  readonly logsTruncated: boolean;
}

export interface WireHistory {
  readonly rev: number;
  readonly seenUntilMs: number;
}

export const HISTORY_PAGE_COMMAND = 'history_page';
export const HISTORY_DELETE_COMMAND = 'history_delete';
export const HISTORY_CLEAR_COMMAND = 'history_clear';
export const HISTORY_MARK_SEEN_COMMAND = 'history_mark_seen';
export const DIRECTORY_SEARCH_COMMAND = 'directory_search';

export type WireHistoryKind = 'outgoing' | 'answered' | 'missed' | 'rejected';

export interface WireHistoryEntry {
  readonly id: string;
  readonly kind: WireHistoryKind;
  readonly peer: string;
  readonly displayName: string | null;
  readonly accountId: string;
  readonly startedAtMs: number;
  readonly durationMs: number;
  readonly connected: boolean;
  readonly reason: string;
  readonly sipStatus: number | null;
}

export interface WireHistoryPage {
  readonly entries: readonly WireHistoryEntry[];
  readonly nextCursor: string | null;
}

export interface WireDirectoryEntry {
  readonly id: string;
  readonly name: string;
  readonly extensions: readonly string[];
  readonly email: string | null;
  readonly department: string | null;
  readonly avatar: string | null;
  readonly source: string;
}

export interface WireDirectoryPage {
  readonly status: 'ok';
  readonly entries: readonly WireDirectoryEntry[];
  readonly nextCursor: string | null;
}

export type WireDirectoryWaitStatus = 'rate_limited' | 'unavailable';

export interface WireDirectoryWait {
  readonly status: WireDirectoryWaitStatus;
  readonly retryAfterSecs: number | null;
}

export interface WireDirectorySuperseded {
  readonly status: 'superseded';
}

export type WireDirectoryResult = WireDirectoryPage | WireDirectoryWait | WireDirectorySuperseded;

export interface WireState {
  readonly core: CoreStatusPayload;
  readonly secretStore: WireSecretStore;
  readonly session: WireSession;
  readonly user: WireUser | null;
  readonly signIn: WireSignIn;
  readonly accounts: readonly WireAccount[];
  readonly manualPolicy: WireManualPolicy;
  readonly calls: readonly WireCall[];
  readonly lastCallFailure: WireCallFailure | null;
  readonly doNotDisturb: boolean;
  readonly audio: WireAudio;
  readonly diagnostics: WireDiagnostics;
  readonly history: WireHistory;
}

export interface SnapshotMessage {
  readonly type: 'snapshot';
  readonly rev: number;
  readonly state: WireState;
}

export interface SliceMessage {
  readonly type: 'slice';
  readonly rev: number;
  readonly patch: Partial<WireState>;
}

export interface NoticeMessage {
  readonly type: 'notice';
  readonly rev: number;
}

export type StreamMessage = SnapshotMessage | SliceMessage | NoticeMessage;

export interface IncomingCallPayload {
  readonly callId: string;
  readonly name: string | null;
  readonly number: string;
  readonly accountLabel: string;
  readonly waiting: boolean;
}

export interface IncomingMessage {
  readonly type: 'incoming';
  readonly rev: number;
  readonly calls: readonly IncomingCallPayload[];
}

export interface ManualInputArgs {
  readonly label: string | null;
  readonly displayName: string | null;
  readonly username: string;
  readonly authUser: string | null;
  readonly domain: string;
  readonly port: number | null;
  readonly transport: WireTransport;
  readonly srtp: WireSrtp;
  readonly password?: string;
}

export interface ManualUpdateArgs {
  readonly id: string;
  readonly input: ManualInputArgs;
}

export interface AccountArgs {
  readonly id: string;
}

export type WireAudioRole = 'capture' | 'playback' | 'ring';

export interface AudioSelectArgs {
  readonly role: WireAudioRole;
  readonly device: string;
}

const STATUSES: readonly CoreStatus[] = ['stopped', 'starting', 'running', 'failed'];

const COMMAND_ERROR_CODES: readonly CommandErrorCode[] = [
  'failed',
  'stopping',
  'invalid_argument',
  'forbidden',
  'busy',
  'not_found',
  'refused',
  'not_signed_in',
  'unavailable',
  'already_exists',
  'cancelled',
];

function findStatus(value: unknown): CoreStatus | null {
  return STATUSES.find((status) => status === value) ?? null;
}

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

export function parseCoreStatus(value: unknown): CoreStatusPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const status = findStatus(value.status);
  const { dataDirReady } = value;
  if (status === null || typeof dataDirReady !== 'boolean') {
    return null;
  }
  return { status, dataDirReady };
}

export function parseCommandError(value: unknown): CommandErrorCode | null {
  return COMMAND_ERROR_CODES.find((code) => code === value) ?? null;
}

function isLinkText(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    value.length <= MAX_DIAL_LINK_LENGTH &&
    /^[\x21-\x7e]+$/.test(value)
  );
}

export function parseDialPrefill(value: unknown): DialPrefillPayload | null {
  if (!isRecord(value)) {
    return null;
  }
  const { kind, target, display } = value;
  if ((kind !== 'number' && kind !== 'sip') || !isLinkText(target) || !isLinkText(display)) {
    return null;
  }
  return { kind, target, display };
}

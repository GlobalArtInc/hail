export type BackendKind = 'mock' | 'tauri';
export type NetworkState = 'online' | 'offline';
export type ServerReachability = 'reachable' | 'unreachable';
export type SessionKind = 'needs-sign-in' | 'signed-in' | 'personal-only';
export type CoreStatus = 'stopped' | 'starting' | 'running' | 'failed';
export type AccountKind = 'provisioned' | 'personal';
export type AccountStatus =
  | 'registered'
  | 'registering'
  | 'failed'
  | 'waiting-network'
  | 'needs-update'
  | 'paused'
  | 'off-by-policy';
export type TransportKind = 'auto' | 'udp' | 'tcp' | 'tls';
export type EncryptionMode = 'off' | 'optional' | 'required';
export type QualityLevel = 'good' | 'fair' | 'poor';
export type CallDirection = 'incoming' | 'outgoing';
export type CallOutcome = 'answered' | 'missed' | 'no-answer' | 'rejected';
export type CallPhase = 'ringing' | 'talking' | 'held' | 'consult-waiting';
export type CallSignalling = 'calling' | 'ringing' | 'early-media';
export type TransferKind = 'none' | 'blind' | 'consulting' | 'attended';
export type TransferStage = 'requested' | 'trying' | 'ringing' | 'succeeded';
export type DirectoryStatus = 'ready' | 'loading' | 'error';
export type AudioPermission = 'granted' | 'denied';
export type AudioTest = 'idle' | 'tone' | 'ring';
export type UpdateStatus = 'up-to-date' | 'checking' | 'available' | 'required';
export type ThemePreference = 'system' | 'light' | 'dark';
export type MediaPath = 'direct' | 'relay';
export type SignallingSecurity = 'tls' | 'unencrypted';
export type MediaEncryption = 'none' | 'sdes-srtp' | 'dtls-srtp';
export type DiagnosticsExportStatus = 'idle' | 'running' | 'saved' | 'already-exists' | 'failed';
export type SignInStep =
  | 'address'
  | 'resolving'
  | 'notfound'
  | 'tls'
  | 'offline'
  | 'update'
  | 'methods'
  | 'challenge'
  | 'challenge-error'
  | 'locked'
  | 'change'
  | 'otp'
  | 'newer'
  | 'browser'
  | 'provisioning';
export type SignInMethodKind = 'challenge' | 'browser' | 'unsupported';
export type ChallengeFieldKind = 'text' | 'secret' | 'code' | 'choice';
export type SignInFailure =
  'not-found' | 'tls' | 'offline' | 'needs-update' | 'unavailable' | 'rejected' | 'timed-out';

export interface UserProfile {
  readonly name: string;
  readonly email: string;
  readonly server: string;
  readonly organisation: string;
  readonly id: string | null;
  readonly avatar: string | null;
}

export type RegistrationFailureReason =
  'credentials' | 'forbidden' | 'limit' | 'not-found' | 'tls' | 'server' | 'other';

export interface RegistrationFailure {
  readonly reason: RegistrationFailureReason;
  readonly status: number | null;
  readonly text: string | null;
}

export interface Account {
  readonly id: string;
  readonly label: string;
  readonly address: string;
  readonly authUser: string | null;
  readonly kind: AccountKind;
  readonly status: AccountStatus;
  readonly registrationFailure: RegistrationFailure | null;
  readonly serverLabel: string;
  readonly transport: TransportKind;
  readonly encryption: EncryptionMode;
  readonly registeredSinceMs: number | null;
  readonly ringEnabled: boolean;
  readonly extension: string | null;
  readonly proxy: string | null;
  readonly manual: PersonalAccountDetails | null;
}

export interface PersonalAccountDetails {
  readonly displayName: string | null;
  readonly username: string;
  readonly authUser: string | null;
  readonly domain: string;
  readonly port: number | null;
  readonly transport: TransportKind;
  readonly encryption: EncryptionMode;
}

export interface Party {
  readonly name: string | null;
  readonly number: string;
  readonly extension: string | null;
}

export interface Contact {
  readonly id: string;
  readonly name: string;
  readonly extension: string | null;
  readonly mobile: string | null;
  readonly email: string | null;
  readonly department: string | null;
  readonly title: string | null;
  readonly shared: boolean;
  readonly personal: boolean;
  readonly favourite: boolean;
}

export interface HistoryEntry {
  readonly id: string;
  readonly direction: CallDirection;
  readonly outcome: CallOutcome;
  readonly party: Party;
  readonly accountId: string;
  readonly startedAtMs: number;
  readonly durationSeconds: number;
}

export interface HistoryPageQuery {
  readonly cursor: string | null;
  readonly search: string | null;
}

export interface HistoryPageResult {
  readonly entries: readonly HistoryEntry[];
  readonly nextCursor: string | null;
}

export interface DirectoryQuery {
  readonly text: string;
  readonly cursor: string | null;
  readonly limit: number | null;
}

export interface DirectoryEntry extends Contact {
  readonly extensions: readonly string[];
  readonly source: string | null;
  readonly avatar: string | null;
}

export interface DirectoryPageResult {
  readonly status: 'ok';
  readonly contacts: readonly DirectoryEntry[];
  readonly nextCursor: string | null;
}

export type DirectoryWaitStatus = 'rate-limited' | 'unavailable';

export interface DirectoryWaitResult {
  readonly status: DirectoryWaitStatus;
  readonly retryAfterSecs: number | null;
}

export interface DirectorySupersededResult {
  readonly status: 'superseded';
}

export type DirectorySearchResult =
  DirectoryPageResult | DirectoryWaitResult | DirectorySupersededResult;

export interface CallTransfer {
  readonly kind: TransferKind;
  readonly stage: TransferStage | null;
}

export interface TransferRequest {
  readonly id: string;
  readonly target: string;
}

export interface Call {
  readonly id: string;
  readonly line: number;
  readonly party: Party;
  readonly accountId: string;
  readonly direction: CallDirection;
  readonly phase: CallPhase;
  readonly signalling: CallSignalling | null;
  readonly holdPending: boolean;
  readonly remoteHold: boolean;
  readonly ending: boolean;
  readonly transfer: CallTransfer;
  readonly transferRequest: TransferRequest | null;
  readonly elapsedSeconds: number;
  readonly heldSeconds: number;
  readonly muted: boolean;
  readonly encrypted: boolean;
  readonly quality: QualityLevel | null;
  readonly reconnecting: boolean;
  readonly dtmfSent: string;
}

export interface IncomingCall {
  readonly id: string;
  readonly party: Party;
  readonly accountId: string;
  readonly accountLabel?: string;
  readonly waiting?: boolean;
}

export interface TransferConsult {
  readonly originalCallId: string;
  readonly consultCallId: string;
}

export interface AudioDevice {
  readonly id: string;
  readonly name: string;
}

export const DEFAULT_AUDIO_DEVICE = 'default';

export interface AudioState {
  readonly available: boolean;
  readonly inputs: readonly AudioDevice[];
  readonly outputs: readonly AudioDevice[];
  readonly inputId: string;
  readonly outputId: string;
  readonly ringerId: string;
  readonly inputChoice: string;
  readonly outputChoice: string;
  readonly ringerChoice: string;
  readonly noiseReduction: boolean;
  readonly autoGain: boolean;
  readonly permission: AudioPermission;
  readonly levelPercent: number;
  readonly test: AudioTest;
}

export interface UpdateState {
  readonly status: UpdateStatus;
  readonly currentVersion: string;
  readonly coreVersion: string;
  readonly availableVersion: string | null;
  readonly requiredVersion: string | null;
  readonly managedBy: string | null;
}

export interface CallStats {
  readonly codec: string;
  readonly rateKbps: number;
  readonly lossPercent: number;
  readonly jitterMs: number;
  readonly rttMs: number;
  readonly mos: number;
  readonly quality: QualityLevel;
  readonly path: MediaPath;
  readonly signallingHost: string;
  readonly localAddress: string;
  readonly publicAddress: string;
  readonly remoteAddress: string;
  readonly partyName: string;
  readonly accountLabel: string;
  readonly elapsedSeconds: number;
}

export interface ReportedCallStats {
  readonly codec: string | null;
  readonly packetsSent: number | null;
  readonly packetsReceived: number | null;
  readonly packetsLost: number | null;
  readonly lossPercent: number | null;
  readonly jitterMs: number | null;
  readonly rttMs: number | null;
  readonly mos: number | null;
  readonly path: MediaPath | null;
  readonly signalling: SignallingSecurity | null;
  readonly mediaEncryption: MediaEncryption | null;
  readonly localAddress: string | null;
  readonly remoteAddress: string | null;
}

export interface DiagnosticsExport {
  readonly fileName: string;
  readonly bytes: number;
  readonly logsTruncated: boolean;
}

export interface RegistrationInfo {
  readonly accountId: string;
  readonly label: string;
  readonly renewsInMinutes: number;
  readonly registered: boolean;
}

export interface DiagnosticsState {
  readonly call: CallStats | null;
  readonly registrations: readonly RegistrationInfo[];
  readonly localAddress: string;
  readonly publicAddress: string;
  readonly lossSeries: readonly number[];
  readonly jitterSeries: readonly number[];
  readonly traceEnabled: boolean;
  readonly reported: Readonly<Record<string, ReportedCallStats>>;
  readonly exportStatus: DiagnosticsExportStatus;
  readonly lastExport: DiagnosticsExport | null;
}

export interface SignInMethod {
  readonly id: string;
  readonly label: string;
  readonly kind: SignInMethodKind;
}

export interface ChallengeOption {
  readonly value: string;
  readonly label: string;
}

export interface ChallengeField {
  readonly name: string;
  readonly label: string;
  readonly kind: ChallengeFieldKind;
  readonly required: boolean;
  readonly options: readonly ChallengeOption[] | null;
}

export interface ChallengeForm {
  readonly stepId: string;
  readonly intro: string | null;
  readonly fields: readonly ChallengeField[];
}

export interface SignInState {
  readonly step: SignInStep;
  readonly address: string;
  readonly domain: string | null;
  readonly organisation: string | null;
  readonly displayName: string | null;
  readonly methods: readonly SignInMethod[];
  readonly challenge: ChallengeForm | null;
  readonly serverMessage: string | null;
  readonly requiredVersion: string | null;
  readonly provisioningDone: number;
  readonly acceptedAccounts: number;
  readonly failure: SignInFailure | null;
  readonly busy: boolean;
  readonly retryAtMs: number | null;
}

export interface SettingsState {
  readonly personalAccountsAllowed: boolean;
  readonly personalAccountsViewOnly: boolean;
  readonly doNotDisturb: boolean;
}

export interface CoreState {
  readonly status: CoreStatus;
  readonly dataDirReady: boolean;
}

export type SecretStoreBackend =
  'data_protection_keychain' | 'secret_service' | 'login_keychain' | 'memory' | 'ephemeral';

export type SecretStoreKind = 'system' | 'login-keychain' | 'ephemeral';

export interface SecretStoreState {
  readonly kind: SecretStoreKind;
  readonly backend: SecretStoreBackend;
  readonly reason: string | null;
}

export type BackendErrorCode =
  | 'core-failed'
  | 'command-failed'
  | 'core-event-invalid'
  | 'not-available'
  | 'invalid-account'
  | 'personal-accounts-off'
  | 'account-unavailable'
  | 'invalid-target';

export interface BackendError {
  readonly code: BackendErrorCode;
  readonly detail: string | null;
}

export type CallFailureReason = 'rejected' | 'busy' | 'no-answer' | 'failed' | 'network' | 'other';

export interface CallFailure {
  readonly seq: number;
  readonly number: string;
  readonly accountId: string;
  readonly reason: CallFailureReason;
  readonly status: number | null;
}

export interface AppSnapshot {
  readonly nowMs: number;
  readonly core: CoreState;
  readonly secretStore: SecretStoreState | null;
  readonly session: SessionKind;
  readonly revoked: boolean;
  readonly user: UserProfile | null;
  readonly devMode: boolean;
  readonly network: NetworkState;
  readonly server: ServerReachability;
  readonly accounts: readonly Account[];
  readonly contacts: readonly Contact[];
  readonly directoryStatus: DirectoryStatus;
  readonly history: readonly HistoryEntry[];
  readonly newMissedCount: number;
  readonly voicemailCount: number;
  readonly calls: readonly Call[];
  readonly focusedCallId: string | null;
  readonly incoming: readonly IncomingCall[];
  readonly callFailure: CallFailure | null;
  readonly transfer: TransferConsult | null;
  readonly audio: AudioState;
  readonly update: UpdateState;
  readonly diagnostics: DiagnosticsState;
  readonly signIn: SignInState;
  readonly settings: SettingsState;
  readonly error: BackendError | null;
}

export interface PersonalAccountDraft {
  readonly label: string | null;
  readonly displayName: string | null;
  readonly username: string;
  readonly authUser: string | null;
  readonly domain: string;
  readonly port: number | null;
  readonly transport: TransportKind;
  readonly encryption: EncryptionMode;
  readonly password: string;
}

export interface BackendActions {
  submitAddress: (address: string) => void;
  chooseSignInMethod: (methodId: string) => void;
  submitChallenge: (values: Readonly<Record<string, string>>) => void;
  signInBack: () => void;
  signInRestart: () => void;
  continueWithoutServer: () => void;
  signOut: () => void;
  dismissRevoked: () => void;
  retryRegistration: () => void;
  placeCall: (accountId: string, target: Party) => void;
  answer: (callId: string) => void;
  decline: (callId: string) => void;
  hangUp: (callId: string) => void;
  toggleHold: (callId: string) => void;
  toggleMute: (callId: string) => void;
  focusCall: (callId: string) => void;
  sendDtmf: (callId: string, digit: string) => void;
  transferNow: (callId: string, target: Party) => void;
  transferTalkFirst: (callId: string, target: Party) => void;
  completeTransfer: () => void;
  cancelTransfer: () => void;
  acceptTransferRequest: (transferId: string) => void;
  rejectTransferRequest: (transferId: string) => void;
  toggleFavourite: (contactId: string) => void;
  clearHistory: () => void;
  retryDirectory: () => void;
  markHistorySeen: () => void;
  setDoNotDisturb: (enabled: boolean) => void;
  setAccountRing: (accountId: string, enabled: boolean) => void;
  addPersonalAccount: (draft: PersonalAccountDraft) => void;
  updatePersonalAccount: (accountId: string, draft: PersonalAccountDraft) => void;
  removeAccount: (accountId: string) => void;
  setAudioInput: (deviceId: string) => void;
  setAudioOutput: (deviceId: string) => void;
  setAudioRinger: (deviceId: string) => void;
  setNoiseReduction: (enabled: boolean) => void;
  setAutoGain: (enabled: boolean) => void;
  playTest: (kind: AudioTest) => void;
  checkForUpdates: () => void;
  installUpdate: () => void;
  setTrace: (enabled: boolean) => void;
  exportDiagnostics: () => void;
  dismissError: () => void;
}

export interface DevScenario {
  readonly id: string;
  readonly group: DevScenarioGroup;
}

export type DevScenarioGroup = 'app' | 'call' | 'diag' | 'data' | 'about';

export interface DevControls {
  readonly scenarios: readonly DevScenario[];
  readonly signInSteps: readonly SignInStep[];
  applyScenario: (id: string) => void;
  jumpToSignInStep: (step: SignInStep) => void;
  setDevMode: (enabled: boolean) => void;
}

export type SnapshotListener = () => void;
export type Unsubscribe = () => void;

export interface HailBackend {
  readonly kind: BackendKind;
  readonly actions: BackendActions;
  readonly dev: DevControls | null;
  getSnapshot(): AppSnapshot;
  historyPage(query: HistoryPageQuery): Promise<HistoryPageResult>;
  deleteHistoryEntry(id: string): Promise<void>;
  searchDirectory(query: DirectoryQuery): Promise<DirectorySearchResult>;
  avatarUrl(userId: string, token: string): string | null;
  subscribe(listener: SnapshotListener): Unsubscribe;
  start(): Promise<void>;
  stop(): Promise<void>;
}

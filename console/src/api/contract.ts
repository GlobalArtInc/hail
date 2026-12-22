export type Id = string;
export type Timestamp = string;
export type Etag = string;

export type JsonValue = string | number | boolean | null | JsonValue[] | JsonObject;

export interface JsonObject {
  [key: string]: JsonValue;
}

export type FieldErrorCode =
  'required' | 'invalid' | 'too_short' | 'too_long' | 'out_of_range' | 'taken' | 'unknown';

export interface FieldError {
  field: string;
  code: FieldErrorCode;
  detail?: string;
}

export type KnownErrorCode =
  | 'unauthenticated'
  | 'forbidden'
  | 'csrf_invalid'
  | 'not_found'
  | 'validation_failed'
  | 'conflict'
  | 'precondition_failed'
  | 'precondition_required'
  | 'email_taken'
  | 'group_name_taken'
  | 'sip_server_in_use'
  | 'assignment_exists'
  | 'last_auth_method'
  | 'console_sign_in_method'
  | 'last_admin'
  | 'cannot_disable_self'
  | 'cannot_revoke_self'
  | 'idempotency_conflict'
  | 'avatar_too_large'
  | 'avatar_unsupported_format'
  | 'avatar_dimensions'
  | 'avatar_invalid'
  | 'avatar_busy'
  | 'rate_limited'
  | 'service_unavailable'
  | 'internal_error';

export interface Problem {
  type: string;
  title?: string;
  status: number;
  detail?: string;
  code: string;
  request_id?: string;
  errors?: FieldError[];
  sign_in_url?: string;
  retry_after_seconds?: number;
}

export interface Page<T> {
  items: T[];
  next_cursor: string | null;
  total: number | null;
}

export interface ListResponse<T> {
  items: T[];
}

export interface PageQuery {
  cursor?: string;
  limit?: number;
}

export type AdminRole = 'admin';

export interface AdminIdentity {
  id: Id;
  email: string;
  display_name: string;
  roles: AdminRole[];
}

export interface ServerInfo {
  version: string;
  address: string;
}

export interface Session {
  admin: AdminIdentity;
  csrf_token: string;
  dev_mode: boolean;
  organisation_name: string;
  server: ServerInfo;
}

export interface GroupRef {
  id: Id;
  name: string;
}

export interface UserRef {
  id: Id;
  display_name: string;
  email: string;
}

export interface AccountRef {
  id: Id;
  label: string;
  aor: string;
}

export type UserStatus = 'active' | 'disabled';

export interface UserAttributes {
  extension?: string;
}

export interface UserSummary {
  id: Id;
  email: string;
  display_name: string;
  status: UserStatus;
  roles: AdminRole[];
  locked_until: Timestamp | null;
  must_change_password: boolean;
  groups: GroupRef[];
  account_count: number;
  device_count: number;
  last_sign_in: Timestamp | null;
  avatar?: string;
  etag: Etag;
}

export interface User extends UserSummary {
  attributes: UserAttributes;
  created_at: Timestamp;
  password_changed_at: Timestamp | null;
  failed_attempts: number;
}

export interface ViaUser {
  type: 'user';
}

export interface ViaGroup {
  type: 'group';
  group: GroupRef;
}

export type AssignmentVia = ViaUser | ViaGroup;

export interface UserAccountEntry {
  assignment_id: Id;
  position: number;
  account: AccountRef;
  via: AssignmentVia;
}

export interface UserDetail extends User {
  accounts: UserAccountEntry[];
  devices: Device[];
  activity: AuditEntry[];
}

export interface PasswordGenerate {
  mode: 'generate';
}

export interface PasswordSet {
  mode: 'set';
  value: string;
}

export type PasswordSpec = PasswordGenerate | PasswordSet;

export interface UserListQuery extends PageQuery {
  q?: string;
  status?: 'active' | 'disabled' | 'locked';
  group_id?: Id;
}

export interface CreateUserRequest {
  email: string;
  display_name: string;
  attributes?: UserAttributes;
  group_ids: Id[];
  password: PasswordSpec;
}

export interface CreateUserResponse {
  user: User;
  one_time_password: string | null;
  password_unavailable: boolean;
}

export interface UpdateUserRequest {
  email?: string;
  display_name?: string;
  attributes?: UserAttributes;
  must_change_password?: boolean;
}

export interface ResetPasswordRequest {
  password: PasswordSpec;
  must_change: boolean;
  sign_out_devices: boolean;
}

export interface ResetPasswordResponse {
  user: User;
  one_time_password: string | null;
}

export interface UserAccountOrderRequest {
  assignment_ids: Id[];
}

export type GroupSource = 'local' | 'claim' | 'ldap';

export interface GroupSummary {
  id: Id;
  name: string;
  source: GroupSource;
  member_count: number;
  line_count: number;
  override_count: number;
  etag: Etag;
}

export interface Group extends GroupSummary {
  lines: AccountRef[];
}

export interface GroupListQuery extends PageQuery {
  q?: string;
}

export interface GroupMemberQuery extends PageQuery {
  q?: string;
}

export interface CreateGroupRequest {
  name: string;
}

export interface UpdateGroupRequest {
  name: string;
}

export type Transport = 'auto' | 'udp' | 'tcp' | 'tls';
export type Srtp = 'off' | 'optional' | 'required';
export type Dtmf = 'rfc2833' | 'info' | 'inband';
export type NatMode = 'none' | 'stun';
export type CredentialMode = 'static' | 'edge' | 'ephemeral';

export interface Nat {
  mode: NatMode;
  urls: string[];
}

export interface SipServerFields {
  label: string;
  domain: string;
  port: number | null;
  registrar: string | null;
  outbound_proxy: string | null;
  register: boolean;
  register_expires: number;
  transport: Transport;
  srtp: Srtp;
  allow_self_signed: boolean;
  ca_pins: string[];
  rport: boolean;
  keepalive: number | null;
  nat: Nat;
  dtmf: Dtmf;
  voicemail_number: string | null;
  credential_mode: CredentialMode;
}

export interface SipServer extends SipServerFields {
  id: Id;
  account_count: number;
  created_at: Timestamp;
  updated_at: Timestamp;
  etag: Etag;
}

export interface SipServerSummary {
  id: Id;
  label: string;
  domain: string;
  port: number | null;
  transport: Transport;
  srtp: Srtp;
  register_expires: number;
  credential_mode: CredentialMode;
  account_count: number;
  etag: Etag;
}

export interface SipServerRef {
  id: Id;
  label: string;
  domain: string;
}

export interface SipServerCheckRequest {
  domain: string;
  port: number | null;
  transport: Transport;
  srtp: Srtp;
  allow_self_signed: boolean;
  ca_pins: string[];
}

export type SipCheckTransport = 'udp' | 'tcp' | 'tls';
export type SipCheckResolutionMethod = 'explicit_port' | 'srv' | 'address';
export type SipCheckResolutionError = 'not_found' | 'timeout' | 'failed';

export interface SipCheckResolution {
  method: SipCheckResolutionMethod;
  error: SipCheckResolutionError | null;
  naptr: SipCheckTransport[];
}

export type SipProbeOutcome =
  | 'answered'
  | 'timeout'
  | 'refused'
  | 'unreachable'
  | 'tls_failed'
  | 'blocked_by_guard'
  | 'invalid_response';

export type SipProbeClass =
  | 'alive'
  | 'challenge'
  | 'open_registrar'
  | 'forbidden'
  | 'unknown_user'
  | 'server_error'
  | 'other';

export interface SipProbe {
  outcome: SipProbeOutcome;
  status: number | null;
  class: SipProbeClass | null;
}

export type SipTlsVerdict =
  | 'valid'
  | 'name_mismatch'
  | 'expired'
  | 'not_yet_valid'
  | 'untrusted_issuer'
  | 'self_signed'
  | 'pin_mismatch'
  | 'handshake_failed';

export interface SipCheckTls {
  verdict: SipTlsVerdict;
  accepted_by_policy: boolean;
}

export interface SipCheckTarget {
  transport: SipCheckTransport;
  host: string;
  address: string;
  port: number;
  options: SipProbe;
  register: SipProbe;
  tls: SipCheckTls | null;
  round_trip_ms: number | null;
}

export type SipCheckAdviceCode =
  | 'dns_failure'
  | 'guard_blocked'
  | 'no_target_answers'
  | 'effective_transport_rejected'
  | 'effective_transport_unreachable'
  | 'srtp_requires_tls'
  | 'tls_name_mismatch'
  | 'tls_untrusted_issuer'
  | 'tls_certificate_expired'
  | 'open_registrar'
  | 'all_ok';

export interface SipCheckAdvice {
  code: SipCheckAdviceCode;
  transports: SipCheckTransport[];
}

export type SipCheckOverall = 'ok' | 'degraded' | 'failed';

export interface SipServerCheck {
  checked_at: Timestamp;
  domain: string;
  effective_transport: SipCheckTransport;
  srtp: Srtp;
  resolution: SipCheckResolution;
  targets: SipCheckTarget[];
  advice: SipCheckAdvice[];
  overall: SipCheckOverall;
}

export interface AssigneeUser {
  type: 'user';
  id: Id;
  name: string;
}

export interface AssigneeGroup {
  type: 'group';
  id: Id;
  name: string;
  member_count: number;
}

export type Assignee = AssigneeUser | AssigneeGroup;

export interface AssigneeKey {
  type: 'user' | 'group';
  id: Id;
}

export interface Assignment {
  id: Id;
  assignee: Assignee;
  position: number;
  etag: Etag;
}

export interface PasswordState {
  set: boolean;
  changed_at: Timestamp | null;
}

export interface SipAccountFields {
  sip_server_id: Id;
  user: string;
  auth_user: string;
  display_name: string;
  call_display: string | null;
  credential_mode: CredentialMode;
}

export interface SipAccount {
  id: Id;
  sip_server: SipServerRef;
  user: string;
  aor: string;
  auth_user: string;
  display_name: string;
  call_display: string | null;
  credential_mode: CredentialMode;
  password: PasswordState;
  assignments: Assignment[];
  created_at: Timestamp;
  updated_at: Timestamp;
  etag: Etag;
}

export interface SipAccountListQuery extends PageQuery {
  q?: string;
  sip_server_id?: Id;
  unassigned?: boolean;
}

export interface CreateSipAccountRequest extends SipAccountFields {
  password: string;
}

export interface UpdateSipAccountRequest extends SipAccountFields {
  password?: string;
}

export interface CreateAssignmentRequest {
  assignee: AssigneeKey;
  position?: number;
}

export interface UpdateAssignmentRequest {
  position: number;
}

export interface PasswordSettings {
  min_length: number;
  lockout_after: number;
  lockout_minutes: number;
}

export interface AuthMethod {
  id: Id;
  type: string;
  label: string;
  enabled: boolean;
  position: number;
  user_count: number;
  settings: PasswordSettings | null;
  etag: Etag;
}

export interface UpdateAuthMethodRequest {
  enabled?: boolean;
  label?: string;
  settings?: PasswordSettings;
}

export interface AuthMethodOrderRequest {
  method_ids: Id[];
}

export type PolicyKey =
  | 'manual_accounts'
  | 'srtp_required'
  | 'offline_grace_days'
  | 'codecs.desktop.audio'
  | 'max_accounts'
  | 'auto_update'
  | 'allowed_versions'
  | 'session_lifetime_days';

export type ManualAccounts = 'allow' | 'deny' | 'allow_domains' | 'view_only';
export type AutoUpdate = 'auto' | 'ask' | 'paused';
export type Codec = 'opus' | 'g722' | 'pcmu' | 'pcma';

export interface PolicyValues {
  manual_accounts: ManualAccounts;
  srtp_required: boolean;
  offline_grace_days: number;
  'codecs.desktop.audio': Codec[];
  max_accounts: number;
  auto_update: AutoUpdate;
  allowed_versions: string;
  session_lifetime_days: number;
}

export type PolicySettings = Partial<PolicyValues>;

export type PolicyScopeType = 'org' | 'group' | 'user';

export interface PolicyTarget {
  type: PolicyScopeType;
  id?: Id;
}

export interface ScopeOrg {
  type: 'org';
}

export interface ScopeGroup {
  type: 'group';
  id: Id;
  name: string;
}

export interface ScopeUser {
  type: 'user';
  id: Id;
  name: string;
}

export interface SourceDefault {
  type: 'default';
}

export type PolicyScope = ScopeOrg | ScopeGroup | ScopeUser;
export type PolicySource = SourceDefault | PolicyScope;

export interface EffectiveEntry<V> {
  value: V;
  source: PolicySource;
  locked_by: PolicyScope | null;
}

export interface EffectivePolicy {
  manual_accounts: EffectiveEntry<ManualAccounts>;
  srtp_required: EffectiveEntry<boolean>;
  offline_grace_days: EffectiveEntry<number>;
  'codecs.desktop.audio': EffectiveEntry<Codec[]>;
  max_accounts: EffectiveEntry<number>;
  auto_update: EffectiveEntry<AutoUpdate>;
  allowed_versions: EffectiveEntry<string>;
  session_lifetime_days: EffectiveEntry<number>;
}

export interface IgnoredChange {
  key: PolicyKey;
  locked_by: PolicyScope;
}

export interface PolicyLayerInput {
  settings: PolicySettings;
  locked_keys: PolicyKey[];
}

export interface PolicyLayer extends PolicyLayerInput {
  scope: PolicyScope;
  effective: EffectivePolicy;
  ignored: IgnoredChange[];
  etag: Etag;
}

export type DeviceStatus = 'active' | 'revoked';

export interface Device {
  id: Id;
  user: UserRef;
  platform: string;
  os_version: string | null;
  model: string | null;
  app_version: string;
  core_version: string;
  status: DeviceStatus;
  last_seen: Timestamp;
  push_registered: boolean;
  revoked_at: Timestamp | null;
  revoked_by: UserRef | null;
  etag: Etag;
}

export interface DeviceListQuery extends PageQuery {
  q?: string;
  status?: DeviceStatus;
  platform?: string;
  user_id?: Id;
}

export type AuditResult = 'ok' | 'fail';
export type AuditCategory = 'sign_in' | 'devices' | 'credentials' | 'admin' | 'server';
export type AuditActorType = 'user' | 'server' | 'unknown';

export interface AuditActor {
  type: AuditActorType;
  id: Id | null;
  name: string | null;
}

export interface AuditDiffRow {
  field: string;
  before: JsonValue;
  after: JsonValue;
}

export interface AuditDetails {
  diff: AuditDiffRow[];
  params: Record<string, string>;
}

export interface AuditEntry {
  id: Id;
  time: Timestamp;
  actor: AuditActor;
  action: string;
  target: string | null;
  source_ip: string | null;
  result: AuditResult;
  request_id: string | null;
  details: AuditDetails;
}

export type AuditPeriod = '24h' | '7d' | '30d';

export interface AuditQuery extends PageQuery {
  period?: AuditPeriod;
  from?: Timestamp;
  to?: Timestamp;
  q?: string;
  category?: AuditCategory;
  result?: AuditResult;
}

export interface UserCounts {
  total: number;
  disabled: number;
  locked: number;
}

export interface DeviceCounts {
  active: number;
  seen_today: number;
}

export interface AccountCounts {
  total: number;
  unassigned: number;
}

export interface FailedSignIns {
  count: number;
  addresses: number;
}

export interface SetupProgress {
  admin_created: boolean;
  sip_server: boolean;
  account: boolean;
  users: boolean;
  assignment: boolean;
  app_signed_in: boolean;
}

export type AttentionKind =
  'unassigned_accounts' | 'unencrypted_server' | 'locked_user' | 'pending_user';

export type AttentionEntity = 'accounts' | 'sip_server' | 'user';

export interface AttentionLink {
  entity: AttentionEntity;
  id: Id | null;
}

export interface AttentionItem {
  kind: AttentionKind;
  severity: 'warning' | 'danger';
  params: Record<string, string | number>;
  link: AttentionLink;
}

export interface OverviewServer extends ServerInfo {
  dev_mode: boolean;
}

export interface Overview {
  users: UserCounts;
  devices: DeviceCounts;
  accounts: AccountCounts;
  failed_sign_ins: FailedSignIns;
  attention: AttentionItem[];
  recent_activity: AuditEntry[];
  setup: SetupProgress;
  server: OverviewServer;
  enabled_methods: string[];
}

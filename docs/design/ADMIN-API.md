# Hail admin API (draft contract)

Status: draft for the server slices S11a (admin guard, console session, CSRF) and S11b (admin CRUD). The
console (`console/`, slices S13a and S13b) is written against this document and runs today on a mock
implementation of it. Where this file and SERVER.md differ, SERVER.md wins until the difference is
settled in the open questions at the end.

Sources: SERVER §5 (data model), §6 and §6.1 (profile, SIP server fields, policy merge), §9 (admin
console), §12 C-1 (encodings and problem details), C-5 (devices), C-7 (time and value formats);
`crates/hail-proto` for the shapes the apps already read (`SipServer`, `Policy`, `Device`, `Problem`).

## 1. Conventions

### 1.1 Base path, media types, versions

- Every route lives under `/api/v1/admin`. There is no organisation in any path (S-ADR-7).
- Request and response bodies are `application/json`. Errors are `application/problem+json` (§1.4).
- Timestamps are RFC 3339 in UTC with `Z`; IDs are opaque strings; durations are integer seconds or carry
  the unit in the field name (SERVER C-7).
- Every response carries `Cache-Control: no-store`. Responses that contain a one-time password also
  carry `Pragma: no-cache`.
- Unknown request members are rejected with `422 validation_failed`; unknown response members must be
  ignored by the console.

### 1.2 Session, role and CSRF

- The console signs in through the OAuth server (client `hail-console`, browser flow). The result is a
  session cookie: `HttpOnly; Secure; SameSite=Strict`. The cookie is the only credential of this API; there
  is no bearer token and no `Authorization` header here. Console sessions create no Device (SERVER §9).
- Stage 1 has one role, `admin`. Every route requires it. No session: `401 unauthenticated`. A session
  without the role: `403 forbidden`.
- `GET /session` returns the current administrator and a CSRF token. Every request that is not `GET` or
  `HEAD` must send it in `X-CSRF-Token`. A missing, wrong or stale token is `403 csrf_invalid`; the console
  reads a new token with `GET /session` and may retry once.
- `GET /session` without a session answers `401 unauthenticated` with the problem member
  `sign_in_url` (the `/oauth/authorize` URL the console sends the browser to).

### 1.3 Secrets

- SIP account passwords are write-only: accepted in `POST /sip-accounts` and `PUT /sip-accounts/{id}`,
  never returned, never logged, never put in the audit log (a change shows as `changed`, §2.12).
  Responses carry only `password: {set, changed_at}`.
- User passwords are write-only too. The only password a response ever carries is the one-time password
  the server generated (`one_time_password` in `POST /users` and `POST /users/{id}/reset-password`): shown
  once, not stored in clear, not audited.
- No response, error or audit detail may contain a stored secret (S11b acceptance).

### 1.4 Errors

Every error is RFC 9457 problem details (SERVER C-1): `type`, `title`, `status`, `detail`, `code` (stable
snake_case, always present here), plus these members the console reads:

| Member | Meaning |
|---|---|
| `request_id` | Identifier the administrator can quote; appears in the server log and the audit log |
| `errors` | For `422` and field-level `409`: list of `{field, code, detail?}`; `field` is a dotted path in the request body (`ca_pins.0`, `nat.urls`) |
| `sign_in_url` | Only on `401` from `GET /session` |
| `retry_after_seconds` | On `429` and `503`; also sent as `Retry-After` |

Status and `code` table:

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | Malformed JSON or query |
| 401 | `unauthenticated` | No valid console session |
| 403 | `forbidden` | Session without role `admin` |
| 403 | `csrf_invalid` | Missing or wrong `X-CSRF-Token` on an unsafe method |
| 404 | `not_found` | Unknown ID |
| 409 | `conflict` | State conflict without a more specific code (field-level conflicts list `errors`) |
| 409 | `email_taken` | E-mail already used by another user |
| 409 | `group_name_taken` | Group name already used (compared case-insensitively) |
| 409 | `sip_server_in_use` | Deleting a SIP server that still has accounts |
| 409 | `assignment_exists` | The account is already assigned to that user or group |
| 409 | `last_auth_method` | Disabling the last enabled sign-in method |
| 409 | `idempotency_conflict` | `Idempotency-Key` reused with a different body |
| 412 | `precondition_failed` | `If-Match` does not match the current ETag |
| 422 | `validation_failed` | Body or query fails validation; `errors` lists the fields |
| 428 | `precondition_required` | `If-Match` missing where required |
| 429 | `rate_limited` | Too many requests |
| 503 | `service_unavailable` | Database or a dependency is unavailable; nothing was changed |
| 500 | `internal_error` | Anything else; nothing was changed |

Field error codes: `required`, `invalid`, `too_short`, `too_long`, `out_of_range`, `taken`, `unknown`.

### 1.5 Pagination

Lists return `{items, next_cursor, total}`. Query: `limit` (1 to 100, default 25, audit 50) and `cursor`
(opaque; take it from `next_cursor`; an invalid cursor is `422` on the field `cursor`). Order is fixed per
list (below) and stable: ties are broken by ID. `total` is the number of rows matching the filters, or
`null` where counting is expensive (audit). The console keeps a stack of cursors to offer "previous".

### 1.6 Filters and search

Filters are query parameters; empty values are ignored. `q` is a case-insensitive substring match over the
fields named per resource. There is no `sort` parameter in stage 1.

### 1.7 Optimistic concurrency

- Every single-resource `GET` and every response that returns a resource carries `ETag` (a strong
  validator, quoted) and the same value in the body member `etag`.
- `PATCH`, `PUT` (replacement of a resource) and `DELETE` of a single resource require
  `If-Match: <etag>`. Missing: `428 precondition_required`. Different: `412 precondition_failed`, and
  nothing is changed. Exceptions without `If-Match`: state-setting actions (`disable`, `enable`,
  `revoke`), group membership, `account-order`, `auth-methods/order`, and `POST` creations.
- The console shows `412` as "Someone else changed this while you were editing" and offers a reload.

### 1.8 Idempotency

- `GET`, `PUT`, `DELETE` and the state-setting actions are idempotent by definition. Deleting a missing
  membership or assignment is not an error for membership (`DELETE /groups/{id}/members/{userId}` answers
  `204` either way); deleting a missing resource elsewhere is `404`.
- `POST` creations accept `Idempotency-Key: <uuid>`. The server keeps the key, the request hash and the
  response for 24 hours per session. The same key with the same body replays the stored response
  (with `Idempotency-Replayed: true`); the same key with another body is `409 idempotency_conflict`.
  Without the key a retried `POST` creates twice (the second usually fails on uniqueness).
- `POST /users/{id}/reset-password` with `mode: generate` is not idempotent by design: each call makes a
  new password.

### 1.9 Audit

Every change made through this API writes an audit event with the actor (the administrator), `action`,
`target`, the source address, the `request_id` and, for updates, the before/after diff with secrets
masked. Sign-ins, device events and credential deliveries reach the same log from other routes.

## 2. Resources

Types are in §3 (the same text as `console/src/api/contract.ts`).

### 2.1 Session

| Method and path | Request | Response | Notes |
|---|---|---|---|
| `GET /session` | | `Session` | `401 unauthenticated` with `sign_in_url` without a session |
| `POST /session/sign-out` | | `204` | Ends the console session, clears the cookie |

### 2.2 Overview

| Method and path | Response |
|---|---|
| `GET /overview` | `Overview` |

`attention[]` carries a `kind` and `params` the console turns into text: `unassigned_accounts`
`{count, names}`, `unencrypted_server` `{server, transport}`, `locked_user` `{name, count, at, until}`
(`at` and `until` are timestamps), `pending_user` `{name}`. `setup` tells which steps of the first-run
checklist are done. `failed_sign_ins` covers the last 24 hours.

### 2.3 Users

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /users` | `UserListQuery` (`q` over display name and e-mail; `status`; `group_id`) | `Page<User>`, by display name | |
| `POST /users` | `CreateUserRequest` | `201 CreateUserResponse` | `409 email_taken`, `422` |
| `GET /users/{id}` | | `UserDetail` + `ETag` | `404` |
| `PATCH /users/{id}` | `UpdateUserRequest` + `If-Match` | `User` | `404`, `409 email_taken`, `412`, `422`, `428` |
| `POST /users/{id}/disable` | | `User` | `404` |
| `POST /users/{id}/enable` | | `User` | `404` |
| `POST /users/{id}/reset-password` | `ResetPasswordRequest` | `ResetPasswordResponse` | `404`, `422` |
| `PUT /users/{id}/account-order` | `UserAccountOrderRequest` | `UserDetail` | `404`, `422` |

- `status` filter: `active` means not disabled and not locked, `disabled`, `locked` (active and locked
  out now). A user is shown as password-change-pending when `must_change_password` is true.
- `disable` ends the user's console and app sessions and revokes their devices (see open question 8). It
  is idempotent. It cannot stop a static PBX password already copied from a device: the console says so.
- `enable` does not restore revoked devices (SERVER C-5).
- `reset-password`: `password` is `{mode: generate}` or `{mode: set, value}`; `must_change` defaults to
  true in the console; `sign_out_devices` ends all app sessions of the user. A reset also clears a lockout
  and the failed-attempts counter. `value` must satisfy the password method's `min_length`.
- `account-order`: `assignment_ids` must be exactly the assignment IDs of the accounts the user receives
  (direct and through groups). The server renumbers their `position` to 1..n in that order. A line that
  reaches the user through a group changes position for the whole group (open question 7).

### 2.4 Groups

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /groups` | `GroupListQuery` (`q` over name) | `Page<GroupSummary>`, by name | |
| `POST /groups` | `CreateGroupRequest` | `201 Group` | `409 group_name_taken`, `422` |
| `GET /groups/{id}` | | `Group` + `ETag` | `404` |
| `PATCH /groups/{id}` | `UpdateGroupRequest` + `If-Match` | `Group` | `404`, `409`, `412`, `422`, `428` |
| `DELETE /groups/{id}` | `If-Match` | `204` | `404`, `412`, `428` |
| `GET /groups/{id}/members` | `GroupMemberQuery` | `Page<UserRef>`, by display name | `404` |
| `PUT /groups/{id}/members/{userId}` | | `204` | `404` |
| `DELETE /groups/{id}/members/{userId}` | | `204` | `404` (unknown group) |

Deleting a group removes its memberships, its assignments and its policy layer. `source` is `local` in
stage 1; groups from other sources are read-only (`ldap`, `claim`; stage 3).

### 2.5 SIP servers

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /sip-servers` | `PageQuery` | `Page<SipServerSummary>`, by label | |
| `POST /sip-servers` | `SipServerFields` | `201 SipServer` | `422` |
| `GET /sip-servers/{id}` | | `SipServer` + `ETag` | `404` |
| `PUT /sip-servers/{id}` | `SipServerFields` + `If-Match` | `SipServer` | `404`, `412`, `422`, `428` |
| `DELETE /sip-servers/{id}` | `If-Match` | `204` | `404`, `409 sip_server_in_use`, `412`, `428` |

`PUT` replaces every field; omitted nullable fields are not allowed (send `null`). Stage 1 fields of
SERVER §6.1 only: label, domain, port, registrar, outbound proxy, register on/off and interval, transport,
SRTP, self-signed, `ca_pins`, rport, keep-alive, NAT (`none` or `stun` with URLs), DTMF, voicemail number
and credential mode (`static`). Stage 2 and 3 fields (TURN, ICE, custom DNS, port ranges, dial plan, PAI,
forced proxy, unique user per registration) are added when their slices land; unknown members are
rejected until then. Changes reach signed-in apps through `profile_changed`.

### 2.6 SIP accounts and assignments

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /sip-accounts` | `SipAccountListQuery` (`q` over name, address and auth user; `sip_server_id`; `unassigned`) | `Page<SipAccount>`, by name | |
| `POST /sip-accounts` | `CreateSipAccountRequest` | `201 SipAccount` | `409 conflict` (field `user`), `422` |
| `GET /sip-accounts/{id}` | | `SipAccount` + `ETag` | `404` |
| `PUT /sip-accounts/{id}` | `UpdateSipAccountRequest` + `If-Match` | `SipAccount` | `404`, `412`, `422`, `428` |
| `DELETE /sip-accounts/{id}` | `If-Match` | `204` | `404`, `412`, `428` |
| `POST /sip-accounts/{id}/assignments` | `CreateAssignmentRequest` | `201 Assignment` | `404`, `409 assignment_exists`, `422` |
| `PATCH /assignments/{id}` | `UpdateAssignmentRequest` + `If-Match` | `Assignment` | `404`, `412`, `422`, `428` |
| `DELETE /assignments/{id}` | `If-Match` | `204` | `404`, `412`, `428` |

- `user` is the user part of the address; the server builds `aor` as `sip:{user}@{domain}` from the server
  domain. `auth_user` defaults to `user` in the console, not on the server.
- `password` on `PUT` is optional: omitted means unchanged; an empty string is `422 required`.
- Assignments are listed on the account; the user card shows the same rows from the user's side
  (`UserDetail.accounts`). An assignment targets a user or a group (a group assignment is a shared line).
  `position` is a positive integer that orders the line in each recipient's account list; lower first.
  When `position` is omitted on create the server uses one more than the assignee's highest.
- Deleting an account deletes its assignments.

### 2.7 Sign-in methods

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /auth-methods` | | `ListResponse<AuthMethod>`, by `position` | |
| `PATCH /auth-methods/{id}` | `UpdateAuthMethodRequest` + `If-Match` | `AuthMethod` | `404`, `409 last_auth_method`, `412`, `422`, `428` |
| `PUT /auth-methods/order` | `AuthMethodOrderRequest` | `ListResponse<AuthMethod>` | `422` |

Stage 1 has one method (`password`, ID `local`). `settings` is `null` for a method type this console does
not know how to configure. Enabling a method restores access after "none enabled". The server refuses to
disable the last enabled method. Password settings: `min_length` 8 to 128, `lockout_after` 3 to 100,
`lockout_minutes` 1 to 1440. The order is what apps list (discovery `auth_methods`).

### 2.8 Policies

Three layers: organisation, group, user (SERVER §6, policy merge). A layer is identified by a path:

| Method and path | Request | Response |
|---|---|---|
| `GET /policies/org` | | `PolicyLayer` + `ETag` |
| `GET /policies/groups/{id}` | | `PolicyLayer` + `ETag` |
| `GET /policies/users/{id}` | | `PolicyLayer` + `ETag` |
| `PUT /policies/org`, `/policies/groups/{id}`, `/policies/users/{id}` | `PolicyLayerInput` + `If-Match` | `PolicyLayer` |
| `POST /policies/org/preview`, `/policies/groups/{id}/preview`, `/policies/users/{id}/preview` | `PolicyLayerInput` | `PolicyLayer` (nothing saved) |

- `settings` holds only the keys this layer sets; an absent key means "inherit". `locked_keys` lists the keys
  this layer locks for the layers below it. `PUT` replaces both. A layer that was never saved reads as
  empty with an ETag for version 0.
- `effective` is the merge as seen at this layer: organisation for `org`; organisation and this group for a
  group layer; organisation, the user's groups (sorted by name, then ID, byte by byte) and the user for a
  user layer. For every key it gives `value`, `source` (`default`, or the layer that set it) and `locked_by`
  (the layer that locked it, or `null`). A lower layer cannot change a locked key: the change is ignored and
  listed in `ignored`.
- `preview` computes `effective` and `ignored` for a draft layer without saving it; the console calls it on
  every edit.
- Keys are flat dotted names; this API uses `codecs.desktop.audio` where the profile nests
  `codecs.desktop.audio` (the server maps between them). Locking `codecs.desktop.audio` locks that list.
  Locking `auto_update` is stored as locks on both `auto_update` and `allowed_versions` (the console sends
  both).
- Keys and values: `manual_accounts` (`allow`, `deny`, `allow_domains`), `srtp_required` (boolean),
  `offline_grace_days` (1 to 365), `codecs.desktop.audio` (ordered list of `opus`, `g722`, `pcmu`, `pcma`;
  at most 5), `max_accounts` (1 to 100; absent means unlimited), `auto_update` (`auto`, `ask`, `paused`),
  `allowed_versions` (comma-separated version bounds such as `>=1.0.0, <2.0.0`), `session_lifetime_days`
  (1 to 365). Defaults when no layer sets a key: `deny`, `false`, 7, `opus pcmu pcma`, unlimited, `ask`,
  empty, 180.
- Overrides are counted per group in `GroupSummary.override_count` (the number of keys in its layer).

### 2.9 Devices

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /devices` | `DeviceListQuery` (`q` over user name, e-mail and model; `status`; `platform`; `user_id`) | `Page<Device>`, by `last_seen` descending | |
| `POST /devices/{id}/revoke` | | `Device` | `404` |

Revoking signs the installation out for good (SERVER C-5): its sessions end, the app wipes provisioned
secrets on its next refresh and the device is never reactivated. It is idempotent. It cannot take back a
static PBX password the device already holds; the console says so in the confirmation. A device record has
no secret, push handle or HPKE key.

### 2.10 Audit log

| Method and path | Request | Response |
|---|---|---|
| `GET /audit` | `AuditQuery` | `Page<AuditEntry>`, newest first, `total: null` |

- `period` (`24h`, `7d`, `30d`) is relative to the server clock; `from` and `to` give an explicit range and
  are ignored when `period` is set. `q` matches actor name, target and action code. `category` groups
  action codes: `sign_in` (`auth.*`), `devices` (`device.*`), `credentials` (`credentials.*`), `admin`
  (everything an administrator changes), `server` (`server.started`, `dev_mode_enabled`).
- `action` is a stable code; the console turns known codes into text and shows other codes as "Other event".
  Codes used in stage 1: `auth.sign_in`, `auth.sign_in_failed`, `auth.token_reuse`, `credentials.delivered`,
  `device.revoked`, `server.started`, `dev_mode_enabled`, `user.created`, `user.updated`, `user.disabled`,
  `user.enabled`, `user.password_reset`, `group.created`, `group.updated`, `group.deleted`,
  `group.member_added`, `group.member_removed`, `sip_server.created`, `sip_server.updated`,
  `sip_server.deleted`, `account.created`, `account.updated`, `account.deleted`, `assignment.created`,
  `assignment.deleted`, `method.updated`, `policy.updated`.
- `details.diff` lists changed fields with `before` and `after`; secret fields appear as the string
  `changed`. `details.params` carries strings the console puts into the action text (`device`, `account`,
  `user`, `value`).
- Entries cannot be edited or deleted through this API.

## 3. TypeScript types

The block below is the content of `console/src/api/contract.ts`, character for character; a test in
`console` fails when the two differ. After a change run `pnpm --filter @hail/console contract:sync`.

<!-- contract:begin -->

```ts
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
  | 'idempotency_conflict'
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
  locked_until: Timestamp | null;
  must_change_password: boolean;
  groups: GroupRef[];
  account_count: number;
  device_count: number;
  last_sign_in: Timestamp | null;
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
export type CredentialMode = 'static';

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
  account_count: number;
  etag: Etag;
}

export interface SipServerRef {
  id: Id;
  label: string;
  domain: string;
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

export type ManualAccounts = 'allow' | 'deny' | 'allow_domains';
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
  max_accounts: EffectiveEntry<number | null>;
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
```

<!-- contract:end -->

## 4. Validation

Limits the mock and the console enforce today (the server decides the final numbers):

| Field | Rule |
|---|---|
| e-mail | Required; one `@`, a dot in the domain; unique among users, ignoring case |
| display name, label, group name, account name | Required after trimming |
| password (set by an administrator) | At least the password method's `min_length` (default 12) |
| SIP domain, registrar | Host name: letters, digits, dots and hyphens; no scheme, no path |
| port | Empty (SRV and NAPTR) or 1 to 65535 |
| registration interval | 60 to 86400 seconds |
| keep-alive | Empty (transport default) or 5 to 300 seconds |
| outbound proxy | `sip:` or `sips:` URI without a path |
| `ca_pins` | Each `sha256:` plus 44 standard base64 characters (SERVER C-7) |
| STUN URLs | At least one when NAT is `stun`; each starts with `stun:` or `stuns:` |
| voicemail number | Digits, `*` and `#` |
| account user part | Letters, digits and `. _ + -`, 1 to 64 characters; unique per SIP server |
| account auth user | Required |

## 5. Differences from SERVER.md and hail-proto

- Problem details add `request_id`, `errors`, `sign_in_url` and `retry_after_seconds`; `code` is always
  present on this API.
- The policy keys `auto_update` (three modes), `allowed_versions` and `session_lifetime_days` do not exist in
  `hail-proto::Policy` (`auto_update` is a boolean there, the version range is `update.min_version` and
  `update.max_version`, the session lifetime is a constant in stage 1).
- Credential mode is on the SIP server here; SERVER §5 puts it on the account.
- `Device` is the C-5 representation plus `user`, `revoked_at` and `revoked_by`.

## 6. Open questions for the server slice (S11a/S11b)

1. **Console sign-in and the cookie.** Which route turns the OAuth code of `hail-console` into the session
   cookie (a server-side callback that holds the PKCE verifier, or the SPA)? This draft assumes the server
   does it and the SPA only follows `sign_in_url`. Cookie names and lifetime are open.
2. **CSRF token.** Synchroniser token returned by `GET /session` and sent in `X-CSRF-Token`. Rotation per
   session or per request? Does a stale token on `403 csrf_invalid` mean "read `/session` again"?
3. **ETag duplicated in the body (`etag`).** Kept so the SPA never reads headers for state; confirm the
   server can emit both.
4. **Problem members beyond hail-proto's `Problem`.** `request_id`, `errors`, `sign_in_url`,
   `retry_after_seconds` need adding to `hail-proto` and the OpenAPI document.
5. **Policy keys not in `hail-proto::Policy`.** `auto_update` as three modes, `allowed_versions`,
   `session_lifetime_days`; flat `codecs.desktop.audio` instead of nested `codecs`; `recording` and
   `show_sip_domains` are not exposed; `manual_accounts: allow_domains` needs a domain list (not drawn);
   "unlimited" cannot be set as an override below a layer that set `max_accounts`.
6. **Credential mode on server or account.** The form puts it on the server; the data model on the account.
7. **Reordering a shared line.** A group assignment has one `position` for every member, so moving it on one
   user's card moves it for the whole group. Alternative: a per-user order table.
8. **Disabling a user.** The mock revokes all of the user's devices. SERVER C-5 says revocation is per device;
   confirm what `disable` does to sessions and devices, and what `enable` brings back.
9. **`sign_out_devices` on reset.** Ends sessions only, or revokes devices too?
10. **No delete for users.** Stage 1 only disables. Is deletion (and the right to erasure) needed, and what
    happens to audit rows that name the user?
11. **Unlocking.** A locked user can be unlocked only by a password reset here. A separate
    `POST /users/{id}/unlock` is not drawn in the mockups.
12. **Audit.** `q` semantics and indexes; retention; export (stage 3); cursor stability while new events
    arrive (this draft uses a `(time, id)` cursor).
13. **Counting.** `total` on lists costs a `count(*)`; acceptable at stage 1 sizes? Audit omits it.
14. **Validation numbers.** The limits in §4 are assumptions of this draft.
15. **Password rules.** Is `min_length` of the password method the only rule for admin-set passwords?
16. **One-time passwords.** Generated by the server, returned once, never stored in clear: confirm the entropy
    (the mock shows 16 characters in four groups) and that they are excluded from every log.
17. **Login page facts.** The console's sign-in screen needs the organisation name, `dev_mode`, the server
    address and (optionally) the version before any session exists. Discovery has the first three; the
    version is missing, so the footer line is hidden when it is unknown. Alternative: an unauthenticated
    `GET /api/v1/admin/public`.
18. **Sorting.** Fixed per list in stage 1; add `sort` later if wanted.
19. **Rate limits** on admin routes (429) and per-session request limits are not specified.
20. **Embedding.** The built console is served under `/console/` with a strict CSP (`default-src 'self'`);
    the build has no inline script or style and loads no external resource. Confirm the path and the
    fallback to `index.html` for client-side routes.

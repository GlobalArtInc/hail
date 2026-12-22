# Hail admin API (draft contract)

Status: draft for the server slices S11a (admin guard, console session, CSRF) and S11b (admin CRUD). The
console (`console/`, slices S13a and S13b) is written against this document and runs today on a mock
implementation of it. Where this file and SERVER.md differ, SERVER.md wins unless §6 records a decision
that changes it.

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
- The built console is served under `/console/`. A path below it is answered by `index.html` for
  client-side routes when it is visible ASCII without space, `%` or `\`, has no empty or dot-leading
  segment and at most one trailing slash, its last segment has no `.`, and its first segment is not
  `assets` or a reserved name (`sign-in`, `callback`, `sign-out`, `session`, `api`). A last segment with a
  `.` and no trailing slash names a built file; every other path, and a missing file, is `404`.
  Client-side routes therefore must not put a `.` into the last segment or a percent-encoded character
  into any segment; a route that needs one changes this rule first. Its responses carry a strict CSP
  (`default-src 'self'`, `frame-ancestors 'none'`) and `X-Content-Type-Options: nosniff`; the build has no
  inline script or style and loads no external resource (decision 20).

### 1.2 Session, role and CSRF

Decisions 1 and 2 (§6) shape this section; both are to be confirmed by the security review in S11a.

- The console signs in through the OAuth server (client `hail-console`, browser flow with PKCE).
  `GET /console/sign-in` creates the state and the PKCE verifier, keeps both in a short-lived sign-in
  cookie and redirects to `/oauth/authorize` with `method=local` and the redirect URI
  `<issuer>/console/callback` (SERVER §4 "Hosted sign-in page"), the only one `hail-console` may use;
  both come from the server's configuration, never from the request. `GET /console/callback` checks
  the state, exchanges the code and sets the session cookie; the SPA never sees the code or a token and
  only follows `sign_in_url`. The cookie name starts with `__Host-` and the cookie is
  `HttpOnly; Secure; SameSite=Strict; Path=/`; its name and lifetime are server settings. Until S11b
  adds the `[console]` configuration section they are fixed at `__Host-hail-console` and 8 hours.
- A user without the role `admin` who completes the sign-in gets no console session: the callback
  answers `400 sign_in_failed` as for any failed sign-in, and the audit log records `sign_in_failed`
  for that user with `client_id` `hail-console` and no reason.
- The cookie is the only credential of this API. Admin routes do not accept a bearer token or an
  `Authorization` header: a request that carries one is `401 unauthenticated` even with a valid
  cookie, so no proxy may add `Authorization` (Basic auth, for example) to requests for the server's
  host (SERVER §10). The console session cookie is not accepted on `/api/v1/me/*`. Every path below
  `/api/v1/admin` passes this check, whichever part of the server registers the route. Console
  sessions create no Device (SERVER §9).
- A code issued to `hail-console` can also be exchanged at `/oauth/token` by whoever holds the PKCE
  verifier. The bearer token it gives is accepted on `/api/v1/me/*` as a token of the same user without
  a device (credential delivery refuses it, SERVER C-8) and is `401` on admin routes, so it grants
  nothing the user does not already have. Its refresh family lives by `tokens.refresh_ttl_secs`, not
  by the console session lifetime.
- Known limitation: a `401` from this API carries no `WWW-Authenticate` header, which RFC 9110 §15.5.2
  requires; a cookie session has no registered authentication scheme and this contract names none.
- Stage 1 has one role, `admin`. Every route requires it. No session: `401 unauthenticated`. A session
  without the role: `403 forbidden`.
- `GET /session` returns the current administrator and a CSRF token. The token is a synchroniser token
  bound to the session: it does not change per request. Every request that is not `GET` or `HEAD` must
  send it in `X-CSRF-Token`, and on these requests the server also checks that `Origin` is the console
  origin and that `Sec-Fetch-Site`, when present, is `same-origin`. A missing, wrong or stale token, or a
  failed origin check, is `403 csrf_invalid`.
- On `403 csrf_invalid` the console reads `GET /session` again, keeps the new token in memory and repeats
  the request exactly once, with the same body and the same `Idempotency-Key`. A second refusal is shown
  as an error.
- `GET /session` without a session answers `401 unauthenticated` with the problem member `sign_in_url`
  (the absolute `/console/sign-in` URL on the server's origin, which the console sends the browser
  to). The console follows it only when it is an `http` or `https` URL on the console's own origin
  whose path starts with exactly one `/` and contains no `\`; it navigates to the absolute URL. Any
  other value is refused with an error on the sign-in page.

### 1.3 Secrets

- SIP account passwords are write-only: accepted in `POST /sip-accounts` and `PUT /sip-accounts/{id}`,
  never returned, never logged, never put in the audit log (a change shows as `changed`, §2.10).
  Responses carry only `password: {set, changed_at}`.
- User passwords are write-only too. The only password a response ever carries is the one-time password
  the server generated (`one_time_password` in `POST /users` and `POST /users/{id}/reset-password`): shown
  once, not stored in clear, not audited. It has at least 128 bits of entropy, is excluded from every log
  and is never part of a stored idempotent response (§1.8).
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
| 409 | `console_sign_in_method` | Disabling the sign-in method the console signs in through (`local`) |
| 409 | `cannot_disable_self` | Disabling the administrator who sends the request |
| 409 | `cannot_revoke_self` | Removing the role `admin` from the administrator who sends the request |
| 409 | `last_admin` | Disabling the last active administrator or removing their role `admin` |
| 409 | `idempotency_conflict` | `Idempotency-Key` reused with a different body |
| 412 | `precondition_failed` | `If-Match` does not match the current ETag |
| 413 | `avatar_too_large` | Picture body above 2 MiB |
| 415 | `avatar_unsupported_format` | Picture is not PNG, JPEG or WebP (checked by content) |
| 422 | `avatar_dimensions` | A side outside 16 to 4096 px, or more than 16 MP |
| 422 | `avatar_invalid` | The picture cannot be decoded |
| 422 | `validation_failed` | Body or query fails validation; `errors` lists the fields |
| 428 | `precondition_required` | `If-Match` missing where required |
| 429 | `rate_limited` | Too many requests; sign-in, `reset-password` and SIP server checks have limits of their own |
| 503 | `avatar_busy` | The server is already processing pictures; carries `Retry-After: 2` |
| 503 | `service_unavailable` | Database or a dependency is unavailable; nothing was changed |
| 500 | `internal_error` | Anything else; nothing was changed |

Field error codes: `required`, `invalid`, `too_short`, `too_long`, `out_of_range`, `taken`, `unknown`.

`429` always carries `Retry-After` and `retry_after_seconds`. Sign-in and `POST /users/{id}/reset-password`
are counted separately from the other admin routes (decision 19), and so are SIP server checks (§2.5).

The console also produces codes of its own, with no server answer behind them: `network_error` (status
`0`, the request did not complete), `invalid_response` (a success without the JSON body the route
promises, or an unusable discovery document), `unparseable_error` (an error body that is not a problem) and
`unsafe_sign_in_url` (§1.2).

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
  validator, quoted) and the same value in the body member `etag` (decision 3).
- `PATCH`, `PUT` and `DELETE` of a single resource require `If-Match: <etag>`. Missing:
  `428 precondition_required`. Different: `412 precondition_failed`, and nothing is changed.
- `If-Match` follows RFC 9110: a comma-separated list of entity tags, possibly over several header
  fields, matches when one tag equals the current ETag byte for byte or is `*`. Weak tags (`W/"…"`)
  never match. A header that is present but matches nothing (empty, unreadable, weak or stale tags) is
  `412`; only a request without any `If-Match` is `428`. ETags are opaque to the console.
- Two routes change a list that belongs to another resource and take that resource's ETag:
  `PUT /users/{id}/account-order` takes the user's ETag and `POST /sip-accounts/{id}/assignments` takes the
  account's ETag. The user's ETag changes when its account order changes; the account's ETag changes when
  one of its assignments is added, changed or removed. A line that reaches the user through a group does
  not change the user's ETag, so `account-order` also compares the set of assignments (§2.3).
- Exceptions without `If-Match`: state-setting actions (`disable`, `enable`, `unlock`, `revoke`), group
  membership, the role `admin`, `auth-methods/order` and the other `POST` creations.
- The console shows `412` as "Someone else changed this while you were editing" and offers a reload. A save
  that takes more than one request (a SIP account and the positions of its assignments) keeps the version
  each step returned, so a retry after a failed later step sends only the steps still pending with current
  ETags.

### 1.8 Idempotency

- `GET`, `PUT`, `DELETE` and the state-setting actions are idempotent by definition. Deleting a missing
  membership or assignment is not an error for membership (`DELETE /groups/{id}/members/{userId}` answers
  `204` either way); deleting a missing resource elsewhere is `404`.
- `POST` creations accept `Idempotency-Key: <uuid>`. The server keeps the key, the request hash and the
  response for 24 hours per session. The same key with the same body replays the stored response
  (with `Idempotency-Replayed: true`); the same key with another body is `409 idempotency_conflict`.
  Without the key a retried `POST` creates twice (the second usually fails on uniqueness).
- A stored response never holds a one-time password. A replay of `POST /users` returns the stored response
  with `one_time_password: null`. When the server generated the password, the replay has
  `password_unavailable: true`; the console then says the password can no longer be shown and offers a
  password reset. When the administrator set the password there is nothing to show, and the replay has
  `password_unavailable: false`. A first answer has `password_unavailable: false`.
- The key is kept per console session together with an HMAC of the method, the path and the raw body,
  keyed by a secret of that session, so the stored fingerprint reveals nothing about a password in the
  body. Two requests with the same key that arrive together create one resource: the second waits for
  the first and then replays its answer. A key is not tied to a route: the same key on another route
  differs in the fingerprint and is `409 idempotency_conflict`.
- The console makes one key per logical submission (one form or action) and keeps it while the outcome is
  unknown: after a network error, `408`, `429` or `5xx` a retry sends the same key. It takes a new key after
  a success, after any other final answer (for example `409` or `422`) and when the form is reset or
  closed. The one repeat after `403 csrf_invalid` (§1.2) also sends the same key.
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
| `POST /users` | `CreateUserRequest` | `201 CreateUserResponse` | `409 email_taken`, `409 conflict`, `422` |
| `GET /users/{id}` | | `UserDetail` + `ETag` | `404` |
| `PATCH /users/{id}` | `UpdateUserRequest` + `If-Match` | `User` | `404`, `409 email_taken`, `412`, `422`, `428` |
| `POST /users/{id}/disable` | | `User` | `404`, `409 cannot_disable_self`, `409 last_admin` |
| `POST /users/{id}/enable` | | `User` | `404` |
| `POST /users/{id}/unlock` | | `User` | `404` |
| `POST /users/{id}/reset-password` | `ResetPasswordRequest` | `ResetPasswordResponse` | `404`, `422`, `429` |
| `PUT /users/{id}/account-order` | `UserAccountOrderRequest` + `If-Match` (user) | `UserDetail` | `404`, `409 conflict`, `412`, `422`, `428` |
| `PUT /users/{id}/roles/admin` | | `User` | `404` |
| `DELETE /users/{id}/roles/admin` | | `User` | `404`, `409 cannot_revoke_self`, `409 last_admin` |
| `GET /users/{id}/avatar` | | `image/jpeg` | `404` |
| `PUT /users/{id}/avatar` | raw `image/png`, `image/jpeg` or `image/webp` | `UserDetail` | `404`, `413 avatar_too_large`, `415 avatar_unsupported_format`, `422 avatar_dimensions`, `422 avatar_invalid`, `429`, `503 avatar_busy` |
| `DELETE /users/{id}/avatar` | | `UserDetail` | `404` |

- `status` filter: `active` means not disabled and not locked, `disabled`, `locked` (active and locked
  out now). A user is shown as password-change-pending when `must_change_password` is true.
- `disable` ends the user's console and app sessions and revokes all of their devices (decision 8). The
  revocation cannot be undone, so the console asks for confirmation. It is idempotent. It cannot stop a
  static PBX password already copied from a device: the console says so.
- Self-lockout protection: `disable` of the administrator who sends the request is
  `409 cannot_disable_self`, and `disable` of the last active administrator is `409 last_admin`. Nothing
  is changed in either case.
- `enable` returns the user and restores nothing: revoked devices stay revoked (SERVER C-5) and the user
  signs in again.
- `unlock` clears a lockout and the failed-attempts counter without touching the password (decision 11).
  It is idempotent and audited as `user.unlocked`.
- `reset-password`: `password` is `{mode: generate}` or `{mode: set, value}`; `must_change` defaults to
  true in the console. `sign_out_devices` ends all console and app sessions of the user except the console
  session that sends the request; it does not revoke devices, which sign in again with the new password
  (decision 9). An administrator may reset their own password: the session that asked keeps running and
  shows the generated password. A reset also clears a lockout and the failed-attempts counter. `value`
  must satisfy the password method's `min_length` (§2.7); a generated password follows §1.3.
- `account-order`: `assignment_ids` must be exactly the assignment IDs of `UserDetail.accounts`, the
  accounts the user receives (direct and through groups, one entry per account). An ID that is not an ID
  or appears twice is `422 invalid` on `assignment_ids.<index>`. A set that differs from the user's
  current set is `409 conflict` with the error `{field: assignment_ids, code: invalid}`: a line added
  through a group does not change the user's ETag, so `If-Match` alone does not catch it; the console
  reloads the user. When the order is the one the user already has, nothing is written: the answer is
  `200` with the same ETag and no audit event. Otherwise the server renumbers their `position` to 1..n
  in that order, which changes the user's ETag and the ETag of every account whose assignment moved, and
  audits `account_order.updated` with the old and new `assignment_ids` and the user's name. A line that
  reaches the user through a group has one `position` for every member, so moving it on one user's card
  moves it for the whole group; the console warns about this. A per-user order is a stage 3 item
  (decision 7). The route is idempotent as every `PUT` (§1.8); it takes no `Idempotency-Key`
  (decision 21).
- `roles` lists the user's roles (stage 1: `admin`). `PUT /users/{id}/roles/admin` grants the role and
  `DELETE /users/{id}/roles/admin` removes it; both answer the user and take no `If-Match`. A change of
  roles changes the user's ETag. Granting a role the user has, or removing one they do not have, answers
  `200` with the same ETag and writes nothing. Removing the role ends the user's console sessions. An
  administrator cannot remove their own role (`409 cannot_revoke_self`), and the role of the last active
  administrator cannot be removed (`409 last_admin`); as for `disable`, the check holds when two
  administrators remove each other's role at the same time. Audited as `user.role_granted` and
  `user.role_revoked`; the latter also carries `details.ended_console_sessions`, the number of console
  sessions it ended. `PATCH /users/{id}` never changes roles (decision 22).
- `avatar` on `User` is an opaque version token, absent when the user has no uploaded picture; a
  Gravatar picture (SERVER §7) never appears in the console. The console builds
  `/api/v1/admin/users/{id}/avatar?v={token}` itself and draws initials when the token is absent or the image
  fails to load. `PUT` and `DELETE` take no `If-Match` and no `Idempotency-Key`, and `DELETE` without a
  picture is `200`. The console scales the chosen file to at most 1024 px on the longer side and sends a JPEG
  (quality 0.9) from a canvas, because the server rejects sides above 4096 px or more than 16 MP; a file the
  browser cannot decode is refused before any request.
- `group_ids` in `POST /users` may name local groups only; a group from another source is `409 conflict`
  and nothing is created (§2.4). An unknown group is `422` on `group_ids.<index>`.
- Users are not deleted in stage 1, only disabled (decision 10).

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
stage 1; groups from other sources are read-only (`ldap`, `claim`; stage 3): adding or removing a member
is `409 conflict`.

### 2.5 SIP servers

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /sip-servers` | `PageQuery` | `Page<SipServerSummary>`, by label | |
| `POST /sip-servers` | `SipServerFields` | `201 SipServer` | `422` |
| `GET /sip-servers/{id}` | | `SipServer` + `ETag` | `404` |
| `PUT /sip-servers/{id}` | `SipServerFields` + `If-Match` | `SipServer` | `404`, `412`, `422`, `428` |
| `DELETE /sip-servers/{id}` | `If-Match` | `204` | `404`, `409 sip_server_in_use`, `412`, `428` |
| `POST /sip-servers/check` | `SipServerCheckRequest` | `SipServerCheck` | `422`, `429` |
| `POST /sip-servers/{id}/check` | | `SipServerCheck` | `404`, `429` |

`PUT` replaces every field; omitted nullable fields are not allowed (send `null`). Stage 1 fields of
SERVER §6.1 only: label, domain, port, registrar, outbound proxy, register on/off and interval, transport,
SRTP, self-signed, `ca_pins`, rport, keep-alive, NAT (`none` or `stun` with URLs), DTMF, voicemail number
and credential mode. On the server `credential_mode` is the mode new accounts of this server start with
(S-ADR-4: the administrator chooses the mode on the SIP server); every account keeps its own (§2.6).
`SipServerSummary` carries it so the account form can preset it. Stage 1 accepts only `static`; `edge`
(stage 2) and `ephemeral` (stage 3) are `422 invalid` on `credential_mode`, and the console shows them
disabled with a note. Stage 2 and 3 fields (TURN, ICE, custom DNS, port ranges, dial plan, PAI,
forced proxy, unique user per registration) are added when their slices land; unknown members are
rejected until then. Changes reach signed-in apps through `profile_changed`.

**Checking a SIP server** (decision 24). `POST /sip-servers/check` checks the settings in the form, saved
or not; `POST /sip-servers/{id}/check` checks the saved server and takes no body (`404` for an unknown
ID). Both need the role `admin` and the CSRF token like every unsafe method, store nothing and take no
`Idempotency-Key`. The literal `check` does not clash with `{id}`: the router prefers the static segment
and IDs are UUIDs. `SipServerCheckRequest` carries only the fields that change the check (`domain`,
`port`, `transport`, `srtp`, `allow_self_signed`, `ca_pins`) under the rules of §4; any other member is
`422 unknown`.

The server resolves the domain, then sends `OPTIONS sip:<domain>` and a `REGISTER` without credentials
from a synthetic user `hail-check-<8 hex digits>` with `Expires: 0` over UDP, TCP and TLS to every address
it found (SERVER §6.2). The answer has one `SipCheckTarget` per transport, host, port and address: the
status and class of each request, the TLS verdict with `accepted_by_policy` (whether the server's
`allow_self_signed` and `ca_pins` accept it) and the round trip of the first answer. `resolution.method`
is `explicit_port` when the server has a port, `srv` when SRV records were used and `address` otherwise;
`resolution.naptr` lists the transports NAPTR offers, for information. Nothing the remote server sends is
passed on except status codes: no reason phrase, no header, no body.

The check describes the SIP server, not what the apps' engine makes of it. `registrar`,
`outbound_proxy` and `register` are not part of the request, so a saved server is checked at its
domain even when it registers elsewhere, through an outbound proxy or not at all. The stage 1 apps
refuse a line whose server has `ca_pins` or a `registrar` or does not register, and do not apply
`allow_self_signed` yet, while the check judges certificates by both fields. An `ok` for such a server
does not mean the apps can use it; the gap closes when the apps apply these fields.

`effective_transport` is the transport the apps use: the configured one, and `tls` for `auto`. `overall`
is `ok` when that transport answers `REGISTER` with `401` or `407` (over TLS with a certificate the
settings accept) and nothing else is wrong; `degraded` when it does with a warning (a registrar that
accepts a registration without a password, a certificate accepted only through `allow_self_signed`, a
certificate problem on another target, an address the guard refused, or another transport that answers
nothing); `failed` when it does not, when SRTP is on without TLS (the apps refuse such a line) or when no
address was found. `advice` is a closed list of codes the console translates; `transports` is filled
only where the table says so:

| Code | When |
|---|---|
| `dns_failure` | No address was found; `resolution.error` says why (`not_found`, `timeout`, `failed`) |
| `guard_blocked` | An address is loopback, private, link-local or otherwise not public and was not contacted |
| `no_target_answers` | No contacted address answered at all |
| `effective_transport_rejected` | The apps' transport answers something other than a challenge, or answers nothing while another transport challenges; `transports` lists the transports that challenge |
| `effective_transport_unreachable` | The apps' transport answers nothing and no other transport challenges |
| `srtp_requires_tls` | SRTP is `optional` or `required` while the apps' transport is not TLS |
| `tls_name_mismatch` | A certificate does not name the domain |
| `tls_untrusted_issuer` | A certificate is self-signed, comes from an unknown issuer or matches no pin |
| `tls_certificate_expired` | A certificate is expired or not yet valid |
| `open_registrar` | A `REGISTER` without a password got a `2xx` answer |
| `all_ok` | Only when `overall` is `ok` |

A `degraded` result caused only by another transport that answers nothing has no advice code; the
targets show it. A check ends within 15 seconds. Each administrator may start 6 checks in any 60
seconds (`[admin] sip_check_per_minute`) and an organisation may run 2 at once; a refused check is
`429 rate_limited` with `Retry-After`, sends nothing and is not audited. `422` and `404` do not count.
A started check runs to its end even when the console disconnects. Every check that ran writes
`sip_server.checked`, also when the guard refused every address: target `sip_server:<id>` or
`sip_domain:<domain>`, `params` `transport` (as configured), `overall`, `targets` (their number),
`advice` (the codes, comma-separated) and `server` (the label of a saved server). It never holds an
address, a host found in DNS or anything the remote server sent. The code joins the list in §2.10
once the console gives it a label (ROADMAP S17); until then the console shows it as another event.

### 2.6 SIP accounts and assignments

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /sip-accounts` | `SipAccountListQuery` (`q` over name, address and auth user; `sip_server_id`; `unassigned`) | `Page<SipAccount>`, by name | |
| `POST /sip-accounts` | `CreateSipAccountRequest` | `201 SipAccount` | `409 conflict` (field `user`), `422` |
| `GET /sip-accounts/{id}` | | `SipAccount` + `ETag` | `404` |
| `PUT /sip-accounts/{id}` | `UpdateSipAccountRequest` + `If-Match` | `SipAccount` | `404`, `412`, `422`, `428` |
| `DELETE /sip-accounts/{id}` | `If-Match` | `204` | `404`, `412`, `428` |
| `POST /sip-accounts/{id}/assignments` | `CreateAssignmentRequest` + `If-Match` (account) | `201 Assignment` | `404`, `409 assignment_exists`, `412`, `422`, `428` |
| `PATCH /assignments/{id}` | `UpdateAssignmentRequest` + `If-Match` | `Assignment` | `404`, `412`, `422`, `428` |
| `DELETE /assignments/{id}` | `If-Match` | `204` | `404`, `412`, `428` |

- `user` is the user part of the address; the server builds `aor` as `sip:{user}@{domain}` from the server
  domain. `auth_user` defaults to `user` in the console, not on the server.
- `credential_mode` is stored on the account, never null, default `static` (SERVER §5 and its migration
  0003; decision 6). The account routes read and write the account's own mode; the console presets a new
  account with the mode of its SIP server. Stage 1 accepts only `static`. There is no inherited or
  read-only "effective" mode.
- `password` on `PUT` is optional: omitted means unchanged; an empty string is `422 required`.
- Assignments are listed on the account; the user card shows the same rows from the user's side
  (`UserDetail.accounts`). An assignment targets a user or a group (a group assignment is a shared line).
  `position` is a positive integer that orders the line in each recipient's account list; lower first.
  When `position` is omitted on create the server uses one more than the assignee's highest.
- Creating, changing and deleting an assignment change the account's ETag (§1.7) and are audited as
  `assignment.created`, `assignment.updated` and `assignment.deleted`.
- Deleting an account deletes its assignments.

### 2.7 Sign-in methods

| Method and path | Request | Response | Errors |
|---|---|---|---|
| `GET /auth-methods` | | `ListResponse<AuthMethod>`, by `position` | |
| `PATCH /auth-methods/{id}` | `UpdateAuthMethodRequest` + `If-Match` | `AuthMethod` | `404`, `409 last_auth_method`, `409 console_sign_in_method`, `412`, `422`, `428` |
| `PUT /auth-methods/order` | `AuthMethodOrderRequest` | `ListResponse<AuthMethod>` | `422` |

Stage 1 has one method (`password`, ID `local`). `settings` is `null` for a method type this console does
not know how to configure. Enabling a method restores access after "none enabled". The server refuses to
disable the last enabled method (`409 last_auth_method`). The console itself signs in only through
`local` (§1.2), so the server also refuses to disable `local` while another method is still enabled
(`409 console_sign_in_method`); `last_auth_method` is checked first. In stage 3, when the console can
sign in through other methods, this rule becomes "the last enabled method the console signs in through"
(decision 23). In stage 1 another method can only be added outside the API.
Password settings: `min_length` 8 to 128, `lockout_after` 3 to 100,
`lockout_minutes` 1 to 1440. `min_length` is also the only rule for a password an administrator sets
(`POST /users`, `reset-password`); the console reads it from this route and validates and hints with it,
with 12 while it is unknown (decision 15). The password method applies `min_length` to the forced change
step of sign-in too; until an administrator saves settings, the route shows the server's `[signin]`
values (`min_password_chars`, `lockout_threshold` and `lockout_max_secs` in minutes, each held to the
ranges above). In stage 1 the sign-in limiter keeps counting with the `[signin]` settings:
`lockout_after` and `lockout_minutes` are stored and shown but not applied. `user_count` of the password
method is the number of active users. Method settings other than these three are never returned.

The order is what apps list (discovery `auth_methods`). It is fixed in stage 1: the console offers no way
to change it (decision 18). `PUT /auth-methods/order` exists for later stages and is audited as
`auth_method_order.updated`.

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
  this layer locks for the layers below it. `PUT` replaces both for the keys of this section only:
  profile keys and locks the API does not show (`recording`, `manual_account_domains`, other codec
  contexts, a lock on all of `codecs`, and the like) are kept as stored, and `preview` merges them the
  same way. A lock on all of `codecs` also reads as a lock on `codecs.desktop.audio` and stays until it is
  removed outside this API. A `PUT` that changes nothing stored keeps the version and the ETag and writes
  no audit event. A layer that was never saved reads as empty with an ETag for version 0. Errors come in
  the order `428`, `400`, `404`, `412`, `422`.
- `effective` is the merge as seen at this layer: organisation for `org`; organisation and this group for a
  group layer; organisation, the user's groups (sorted by name, then ID, byte by byte) and the user for a
  user layer. For every key it gives `value`, `source` (`default`, or the layer that set it) and `locked_by`
  (the layer that locked it, or `null`). A lower layer cannot change a locked key: the change is ignored and
  listed in `ignored`.
- `preview` computes `effective` and `ignored` for a draft layer without saving it; the console calls it on
  every edit.
- Keys are flat dotted names; this API uses `codecs.desktop.audio` where the profile nests
  `codecs.desktop.audio` (the server maps between them). Locking `codecs.desktop.audio` locks that list;
  the server stores it as a lock on the profile context `codecs.desktop`.
  Locking `auto_update` is stored as locks on both `auto_update` and `allowed_versions` (the console sends
  both).
- Keys and values: `manual_accounts` (`allow`, `deny`, `allow_domains`, `view_only`; `view_only` keeps
  the user's manual accounts listed and running but refuses adding or editing one), `srtp_required`
  (boolean), `offline_grace_days` (1 to 365), `codecs.desktop.audio` (ordered list of `opus`, `g722`,
  `pcmu`, `pcma`; at most 5), `max_accounts` (0 to 100; `0` means no limit), `auto_update` (`auto`, `ask`, `paused`),
  `allowed_versions` (comma-separated version bounds such as `>=1.0.0, <2.0.0`), `session_lifetime_days`
  (1 to 365). Defaults when no layer sets a key: `allow`, `false`, 7, `opus pcmu pcma`, `0` (no limit),
  `ask`, empty, the server's session lifetime (180 days). These are the values the profile delivers for
  an unset key; a stored `manual_accounts` value the server does not know reads as `deny` from the layer
  that set it, as the profile delivers it (SERVER C-10).
- An absent key, or a key set to `null`, inherits. "No limit" on `max_accounts` is the explicit value `0`,
  so a lower layer can lift a limit an upper layer set unless that layer locked it (decision 5).
- SERVER §6 and `hail-proto::Policy` use these key names (reconciled in S11b): `allowed_codecs` is gone,
  `auto_update` has the three modes, and `allowed_versions` and `session_lifetime_days` reach the
  profile through the same merge. `recording` stays a stage 3 profile key without an admin key. The
  types of this section are in `hail-proto::admin` and the OpenAPI document.
- `session_lifetime_days` bounds the refresh family of every session that starts while it applies to the
  user; sessions already running keep the end they started with (SERVER §4). It only shortens: a session
  never outlives the server's session lifetime, so a value above it acts as that lifetime. `effective`
  shows the policy value as set, not the shorter of the two.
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
  Codes used in stage 1: `auth.sign_in`, `auth.sign_in_failed`, `auth.token_reuse`, `auth.password_changed`,
  `credentials.delivered`, `device.revoked`, `server.started`, `dev_mode_enabled`, `user.created`,
  `user.updated`, `user.disabled`, `user.enabled`, `user.unlocked`, `user.role_granted`,
  `user.role_revoked`, `user.avatar_set`, `user.avatar_cleared`, `password_reset`,
  `account_order.updated`, `group.created`, `group.updated`, `group.deleted`, `group.member_added`,
  `group.member_removed`, `sip_server.created`, `sip_server.updated`, `sip_server.deleted`,
  `account.created`, `account.updated`, `account.deleted`, `assignment.created`, `assignment.updated`,
  `assignment.deleted`, `method.updated`, `auth_method_order.updated`, `policy.updated`.
- `details.diff` lists changed fields with `before` and `after`; secret fields appear as the string
  `changed`. `details.params` carries strings the console puts into the action text (`device`, `account`,
  `user`, `value`). `user.avatar_set` carries `user` (the display name, or the e-mail when there is
  none), `version` (the new picture token) and `bytes` (the size of the stored JPEG);
  `user.avatar_cleared` carries `user`.
- The cursor is the pair `(time, id)`, so new events do not shift pages already read. Retention is a server
  setting; export is a stage 3 item (decision 12).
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
```

<!-- contract:end -->

## 4. Validation

Starting limits the mock and the console enforce today; the final numbers are fixed in S11b
(decision 14):

| Field | Rule |
|---|---|
| e-mail | Required; one `@`, a dot in the domain; at most 254 bytes; unique among users, ignoring case (final) |
| display name, label, group name, account name | Required after trimming |
| user display name | At most 200 characters, no control characters (final) |
| group name | At most 100 characters, no control characters; unique, ignoring case (final) |
| user extension (`attributes.extension`) | Optional; at most 32 characters, no control characters (final) |
| `group_ids` in `POST /users` | At most 100; a repeated ID counts once (final) |
| `q` in list queries | At most 200 characters, no control characters (final) |
| password (set by an administrator) | At least the password method's `min_length` (8 to 128; 12 while unknown) |
| one-time password (generated) | At least 128 bits of entropy; the mock uses 28 characters from 32 in groups of four |
| SIP domain, registrar | Host name: letters, digits, dots and hyphens; no scheme, no path |
| port | Empty (SRV and NAPTR) or 1 to 65535 |
| registration interval | 60 to 86400 seconds |
| keep-alive | Empty (transport default) or 5 to 300 seconds |
| outbound proxy | `sip:` or `sips:` URI without a path |
| `ca_pins` | Each `sha256:` plus 44 standard base64 characters (SERVER C-7) |
| STUN URLs | At least one when NAT is `stun` and none when it is `none` (`422 invalid` on `nat.urls`); each starts with `stun:` or `stuns:`; a bad URL is reported on `nat.urls` |
| voicemail number | Digits, `*` and `#` |
| account user part | Letters, digits and `. _ + -`, 1 to 64 characters; unique per SIP server |
| account auth user | Required |
| credential mode | `static` in stage 1, on the SIP server and on the account |
| `max_accounts` | `0` (no limit) or 1 to 100 |
| label, display name, account name, auth user, call display | At most 128 characters; no control characters |
| outbound proxy, each STUN URL | At most 512 characters; no control characters |
| `ca_pins`, STUN URLs | At most 16 pins and 8 URLs |
| SIP password | 1 to 1024 bytes, no control characters; never trimmed |
| assignment `position` | 1 to 1000000 |
| list `q` | At most 200 characters |

The SIP rows above are final (S11b). Every text field is trimmed before it is checked and stored, except
passwords. A query parameter the route does not know is `422 unknown`, and a repeated one is `400`.

## 5. Differences from SERVER.md and hail-proto

- Problem details add `request_id`, `errors`, `sign_in_url` and `retry_after_seconds`; `code` is always
  present on this API.
- The profile's `update.min_version` and `update.max_version` come from the server configuration; the
  policy `allowed_versions` travels next to them in `policy` and does not replace them in stage 1.
- Credential mode is stored on the account, as in SERVER §5; the SIP server holds the mode new accounts
  start with (decision 6).
- `Device` is the C-5 representation plus `user`, `revoked_at` and `revoked_by`.

## 6. Decisions

The coordinator settled the questions of earlier drafts on the recommendations of the console review.
Decisions 1 and 2 are to be confirmed by the security review in S11a.

1. **Console session cookie** (to be confirmed by the security review in S11a).
   `GET /console/sign-in` keeps the state and the PKCE verifier in a short-lived cookie; the
   server-side OAuth callback `GET /console/callback` exchanges the code and sets the session cookie.
   `sign_in_url` points to `/console/sign-in`, and S7 allows `hail-console` exactly the redirect URI
   `<issuer>/console/callback`. The cookie is `__Host-`-prefixed, `HttpOnly; Secure; SameSite=Strict;
   Path=/`. The SPA only follows `sign_in_url`. Admin routes do not accept a bearer token, and the
   console cookie is not accepted on `/api/v1/me/*` (§1.2).
2. **CSRF** (to be confirmed by the security review in S11a). A synchroniser token bound to the session,
   not to the request, plus an `Origin` and `Sec-Fetch-Site` check on every unsafe method. A stale token
   is `403 csrf_invalid`; the console reads `/session` again and repeats the request once (§1.2).
3. **ETag in header and body.** Both stay: the `ETag` header and the `etag` member carry the same value
   (§1.7).
4. **Members missing from hail-proto.** The problem members (`request_id`, `errors`, `sign_in_url`,
   `retry_after_seconds`, and `detail` from §1.4) and the policy members this contract adds are added
   to `hail-proto` and the OpenAPI document in S11b (§2.8, §5). Until then the S11a guard answers from
   a server-local type with `request_id` and `sign_in_url` and without `detail`.
5. **"No limit" on `max_accounts`.** An explicit override `0` means no limit; an absent or `null` key
   inherits (§2.8).
6. **Credential mode.** Stored on the account, non-null, default `static` (SERVER §5, migration 0003). The
   mode on the SIP server form is the default for new accounts of that server (S-ADR-4). The account API
   reads and writes the account's own mode. Stage 1 allows only `static`; the console shows the other
   modes disabled with a note. There is no nullable override and no read-only effective mode (§2.5, §2.6).
7. **Shared lines.** One `position` per assignment, shared by every member of a group, with a warning in
   the console; a per-user order is stage 3 (§2.3).
8. **Disable.** Ends the user's sessions and revokes their devices; this cannot be undone and the console
   asks for confirmation. `enable` restores nothing (§2.3).
9. **Reset password.** `sign_out_devices` ends sessions only; devices are not revoked. The console
   session that sends the request is kept, so an administrator who resets their own password is not
   signed out and still sees a generated password (§2.3, decision 22).
10. **Deleting users.** Not in stage 1. The right to erasure is a separate decision that comes with
    anonymising the audit log.
11. **Unlock.** `POST /users/{id}/unlock` is added (§2.3).
12. **Audit.** Cursor on `(time, id)`; retention configurable; export in stage 3 (§2.10).
13. **Counting.** Lists return `total`; the audit log returns `total: null` (§1.5).
14. **Limits.** The numbers in §4 are starting values; S11b fixes the final ones.
15. **Admin-set passwords.** Checked against `min_length` of the password method; the console reads it from
    the method (§2.7).
16. **One-time passwords.** At least 128 bits of entropy, excluded from every log and from idempotent
    replays (§1.3, §1.8).
17. **Sign-in page facts.** No separate public version route; the console hides the version line while the
    version is unknown.
18. **Order of sign-in methods.** Fixed in stage 1 (§2.7).
19. **Rate limits.** Separate limits for sign-in and for `reset-password`, answered with `429` and
    `Retry-After` (§1.4). S11b adds them; S11a has no admin rate limit.
20. **Serving the console.** Under `/console/` with a fallback to `index.html` for paths whose last
    segment has no `.` and that carry no `%` (§1.1), a strict CSP with
    `frame-ancestors 'none'` and `X-Content-Type-Options: nosniff` (§1.1).
21. **Account order.** `PUT /users/{id}/account-order` rests on the user's version: `If-Match` is
    required (`428`, `412`). A repeated or malformed ID is `422` on `assignment_ids.<index>`; a set that
    differs from `UserDetail.accounts` is `409 conflict` on `assignment_ids`, because a line added through
    a group does not change the user's ETag. An unchanged order writes nothing and keeps the ETag;
    otherwise the versions of the user and of every account whose assignment moved change and
    `account_order.updated` is audited. Like every `PUT` it is idempotent by definition and takes no
    `Idempotency-Key` (§1.8). It locks `app_user` (`for no key update`, which does not wait for the
    key-share lock of an assignment insert), then the `sip_account` rows, then the `assignment` rows,
    each in ID order (SERVER §4, Lock order) (§2.3). Disable and a role change lock the administrators
    and the target user `for no key update` too, not `for update`: otherwise a reorder holding one
    administrator, a role change holding another and an assignment insert waiting for the key-share
    lock on it wait in a cycle and the role change answers `500`.
22. **Role `admin`.** Granted and removed only by `PUT` and `DELETE /users/{id}/roles/admin`, never by
    `PATCH /users/{id}`; no `If-Match`, as for group membership. `UserSummary.roles` shows it. Both run
    under the lock on the administrators that `disable` takes: removing one's own role is
    `409 cannot_revoke_self`, and removing it from the last active administrator is `409 last_admin`,
    also when two administrators remove each other's role at once. A repeat answers `200` and writes no
    audit event. Removing the role ends the user's console sessions and changes the user's ETag.
    Resetting one's own password is allowed; `sign_out_devices` keeps the console session that sends the
    request (decision 9). The console screen for roles waits for a mockup.
23. **Console sign-in method.** The console signs in only through `local` (§1.2), so disabling `local` is
    `409 console_sign_in_method`, a code of its own: `last_auth_method` means "the last enabled method"
    and would tell the administrator the wrong reason. `last_auth_method` is checked first. In stage 3,
    when the console can sign in through other methods, the rule becomes "the last enabled method the
    console signs in through" (§2.7).
24. **SIP server check.** Two routes, one for the settings in the form and one for a saved server, both
    `POST` under `/sip-servers` with the role `admin` (§2.5). The server, not the console, sends the SIP
    requests, so it guards against server-side request forgery in one place: every address DNS returns
    is checked before any packet is sent, and the request goes to that address, never to a name resolved
    again. Loopback, unspecified, private, CGNAT, link-local (with `169.254.169.254`), unique-local,
    multicast, broadcast, documentation and reserved ranges, IPv4-mapped and NAT64 forms of them and
    tunnel prefixes are refused unless `[admin] sip_check_allow_private` is set. Limits: 6 a minute per
    administrator, 2 at once per organisation, 15 seconds per check (SERVER §6.2). A target the guard
    refused still shows the address the server's resolver returned, so the administrator sees why it was
    refused (split-horizon DNS that hands out a private address, for one); in exchange an administrator
    learns what the server's resolver answers for names they choose. The audit holds no address.
    Accepted residual risk: the targets and their ports come from SRV records of a domain the
    administrator may control, so one check reaches up to 32 public address and port pairs of their
    choice, and `refused`, `timeout` and `invalid_response` tell an open port from a closed one. The
    guard keeps internal networks out, only status codes come back, and the limits bound the rate.

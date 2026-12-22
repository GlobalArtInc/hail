# Hail server: authentication, provisioning, push, deployment

The Hail server is the control plane of Hail. Each organisation deploys its own (MIT licence, one
installation = one organisation). It tells clients how to sign in, signs them in, and delivers their
SIP accounts and policies. It is **not a PBX**: it never handles calls or media. The only SIP
component Hail ships is the **edge** (S-ADR-5), needed for mobile push wake-up and for deployments
that must not hand PBX passwords to devices.

## 1. Components

| Component | What | Ships as | Run by | Needed from |
|---|---|---|---|---|
| `hail-server` | REST API, OAuth server, provisioning, admin console, directory, audit | Rust binary, OCI image | The organisation | Stage 1 |
| PostgreSQL ≥ 16 | All state | Upstream image in compose, or external | The organisation | Stage 1 |
| `hail-edge` | Kamailio (GPL, separate process) with a fixed config that reads the device lines and upstream rows `hail-server` writes, through database views: device registrar over TLS, upstream registration on behalf of each account over UDP, forking of PBX calls to the lines; push wake-up is not built yet (S-ADR-5 part 1) | OCI image `docker.io/globalartltd/hail-edge` (Quadlet unit `hail-sip-edge`) | The organisation | Stage 2 (iOS) |
| coturn | TURN relay with shared-secret credentials issued by the server | Upstream image | The organisation | Stage 2, optional |
| `hail-push-relay` | Holds the APNs/FCM keys of the store apps; forwards encrypted pushes | Rust binary | The app publisher (project owner) | Stage 2 |

## 2. Server decisions

### S-ADR-1. Rust, one binary, PostgreSQL only

**Decision.** `hail-server` is a single Rust binary (axum, sqlx, rustls, Tokio) with the admin console
embedded as static files. PostgreSQL is the only stateful dependency; cross-replica events use
`LISTEN/NOTIFY`. No Redis, no message broker.

**Why.** The owner prefers Rust; the server and the client core share the `hail-proto` crate
(discovery document, profile schema, API types), so a schema change is one compile error on both sides
instead of two drifting implementations. One binary + Postgres is the simplest thing to self-host.

**Rejected.** Go: stronger SAML (crewjam/saml) and pure-Go Kerberos (gokrb5), but splits the type model
and toolchain; SAML is delegated to brokers (S-ADR-3) and Kerberos uses system GSSAPI, so Go's edge
does not outweigh shared types. Microservices: no load that justifies them.

### S-ADR-2. API style: REST + JSON + OpenAPI, WebSocket for events

**Decision.** REST over HTTPS, described by an OpenAPI 3.1 document generated from Rust types
(`utoipa`). `/api/v1/*` uses JSON request and response bodies; `/oauth/*` follows OAuth encoding
(form-encoded requests, JSON responses), see §12 C-1. Server-to-client notifications over one
WebSocket per client (`/api/v1/events`). The admin console uses a TypeScript client generated from the
same OpenAPI.

**Why.** Every platform has a good HTTP client; easy to debug with curl; proxies and WAFs understand
it; the admin console needs it anyway. Keeping `/oauth/*` OAuth-shaped lets standard OAuth libraries
and proxies work unchanged.

**Rejected.** gRPC (browser console would need grpc-web and a proxy; poorer debuggability for
self-hosters); GraphQL (per-field authorisation and caching complexity for a small, stable API).

**Versioning and compatibility.**
- Major version in the path (`/api/v1`). Within a major version changes are additive only; clients
  ignore unknown fields. A new major runs alongside the old one for at least 12 months.
- Clients send a `Hail-Client` structured header with app, versions, platform and capabilities (§12
  C-6); capabilities are short tokens (`ice`, `video`, `dtls-srtp`, `edge`, `flow-negotiate`).
- Discovery advertises supported API majors and `min_client_version`. Below the minimum the client shows
  "update required" and keeps calling with its cached profile (DESIGN principle 1).
- Each provisioned account carries `requires` capability tokens. A client lacking one shows that account
  as "needs update" instead of applying a half-understood configuration (§12 C-10).

## 3. Discovery

The user types a server address (`hail.example.com`, a full URL) or a work e-mail. The client resolves:

1. URL or host: `GET https://<host>/.well-known/hail` (redirects followed only within HTTPS).
2. E-mail `user@example.com`: `https://example.com/.well-known/hail`, then DNS SRV
   `_hail._tcp.example.com` → host, then step 1. The client tries at most 3 SRV targets, lowest
   priority first and, within a priority, the higher weight first (a fixed order, not RFC 2782's random
   pick). Whole discovery gives up after 60 seconds.
3. Pre-set by MDM / managed app config, QR code or `hail://connect?server=...` link (stage 3).

A document is accepted only from its issuer's own origin: the origin that finally serves it (after
redirects) must equal the origin of `issuer`. So the e-mail domain, or an SRV target, either serves a
document naming itself as issuer or redirects over HTTPS (at most 3 hops) to the issuer's own
`/.well-known/hail`; a document naming another issuer is rejected. The client checks `api` and
`min_client_version` before it uses the API (C7, not the sign-in client).

The discovery document is public, cacheable for 5 minutes, and contains no secrets. Its shape is final
from stage 1; a stage 1 server lists only `local`. Hail servers always emit `dev_mode`. Endpoints are
paths resolved against `issuer` and must be same-origin with it (§12 C-11); methods are parsed one by
one (§12 C-10). Example of a stage 3 server:

```json
{ "issuer": "https://hail.example.com", "name": "Example Corp", "api": [1], "min_client_version": "1.0.0",
  "dev_mode": false,
  "auth_methods": [
    { "id": "local", "type": "password", "label": "Hail account", "flow": "challenge" },
    { "id": "corp-sso", "type": "oidc", "label": "Example SSO", "flow": "browser" },
    { "id": "ad", "type": "kerberos", "label": "Windows sign-in", "flow": "negotiate", "spn": "HTTP/hail.example.com" } ],
  "endpoints": { "authorize": "/oauth/authorize", "token": "/oauth/token", "challenge": "/oauth/challenge", "revoke": "/oauth/revoke" },
  "branding": { "logo": "/branding/logo.svg", "accent": "#0A66C2" } }
```

## 4. Authentication

### S-ADR-3. The Hail server is the OAuth authorisation server for its own clients

**Decision.** Every sign-in ends at the Hail server's `/oauth/token`, which issues Hail tokens in
exchange for an authorization code bound by PKCE. Identity sources are plug-in **methods** behind it.
Clients implement **flows**, not methods (DESIGN §4):

| Flow | Methods using it | Client support |
|---|---|---|
| `challenge` | Local password (stage 1); LDAP bind, TOTP step (stage 3) | Stage 1: generic step loop on `/oauth/challenge`, fields described by the server, ends in a code (modelled on draft-ietf-oauth-first-party-apps; §12 C-2 to C-4) |
| `browser` | Server-hosted password page (stage 1, used by the console); OIDC, SAML via broker (stage 3) | Stage 1: system browser, authorization code + PKCE to the Hail server, which brokers to any IdP |
| `negotiate` | Kerberos / SPNEGO | Stage 3, needs a client update (OS GSSAPI/SSPI) |
| `device` | Any `browser` method, completed on another device (RFC 8628) | Stage 3, needs a client update |

**Why.** Upstream IdPs register exactly one redirect URI (the Hail server's callback), not per-platform
app URIs; the client knows one protocol; claim mapping and just-in-time user creation live in one
place. With both generic flows in clients from stage 1, adding OIDC, LDAP or TOTP to a server is a
server change only. One token-issuing path (code + PKCE at `/oauth/token`) for every flow keeps device
binding, refresh rotation and DPoP in one place. Okta, Entra ID and Google are OIDC presets, not
separate code.

**Rejected.** Clients talking to IdPs directly (every IdP must know every client redirect, claim mapping
duplicated in every app); OAuth password grant (removed in OAuth 2.1; the challenge endpoint gives the
same native UX with room for MFA steps); tokens returned directly by `/oauth/challenge` (second
token-issuing path, no PKCE protection of the result); native SAML (Rust SAML libraries depend on
xmlsec FFI and signature-wrapping bugs are a known attack class; Keycloak/Authentik broker SAML to OIDC
today).

Method plug-in contract: a Rust trait with `describe()` (discovery entry), and either
`begin_browser()/finish_callback()` or `challenge(step, input)`; result is a verified identity
(method id, subject, claims) that the identity-mapping layer turns into a Hail user. The stage 1
password method is implemented through this trait, not beside it.

The challenge protocol (parameters, PKCE, `status` discriminator, errors, `auth_session`) is fixed in
§12 C-2 to C-4.

**Method scope.**

| Method | Stage | Notes |
|---|---|---|
| Local password (Argon2id), challenge and hosted page | 1 | Rate limiting and lockout; forced change after `admin init` |
| Generic OIDC with presets | 3 (DESIGN open question 2: could move to 2) | ID token validation via issuer JWKS, PKCE + nonce to upstream, JIT optional, group claims mapping |
| Kerberos / SPNEGO | 3 | System GSSAPI (MIT krb5) via `libgssapi`, keytab from config |
| LDAP bind | 3 | LDAPS or StartTLS mandatory; search-then-bind; filter values escaped |
| TOTP second factor (local users) | 3 | RFC 6238, recovery codes. External IdPs do their own MFA |
| Device code | 3 | Fallback when loopback redirect is blocked, and for thin clients |
| Admin API tokens | 3 | Scoped, hashed, for automation only; never for softphone sign-in |
| SAML 2.0 native | 4, on demand | Until then: documented Keycloak/Authentik broker setup |
| WebAuthn / passkeys (local users) | 4 | In the browser flow |

### Bootstrap and development mode

Production mode is the default and has **no built-in accounts**.
- `hail-server admin init --email <address>` first applies pending migrations, then creates the
  organisation and the first admin. The password comes from `--password-file <path>` and must meet the
  password policy; without it a random 24-character password is generated and printed once to stdout
  (see §10, First administrator, for why automation should use the file). Either way the account is
  flagged `must_change_password` and the first sign-in forces a change. A second `init` on an
  initialised database refuses to run. `init` takes the organisation advisory lock (the one start-up
  bootstrap takes) before it checks for accounts and inserts `app_user`, `user_password` and the admin
  role in one transaction, so concurrent runs create one admin. It writes the audit event `user.created`
  with actor `system`; the details carry the role, `must_change_password`, `dev_seeded` and the password
  source (`generated`, `file` or `development`), never the password. SIGTERM or SIGINT stops `init` at
  any step: before the commit it cancels the database query it waits on, rolls back and exits non-zero
  saying nothing was created; during the commit it exits non-zero saying the admin may or may not exist,
  and a second `init` tells which. If the database does not answer the cancel and `init` keeps waiting
  for its connections to close, a second signal exits immediately with the same message.
- `hail-server admin reset-password --email <address>` sets a new password the same way (file or
  one-time password printed once, a file password must meet the policy), flags the account
  `must_change_password`, revokes its sessions and refresh tokens, deletes its unused sign-in codes and
  writes the audit event `password_reset`. It follows the password reset lock order (§4, Lock order).

Development mode exists only for local tests and is switched on solely by `HAIL_DEV_MODE=1`:
- On an empty database it seeds the organisation "Development" and user `admin` with password `admin`,
  flagged `dev_seeded`, under the same lock and with the same `user.created` event as `init`. On a
  non-empty database it seeds nothing.
- The server listens only on loopback addresses. A non-loopback listen address makes start-up fail
  unless `HAIL_DEV_MODE_ALLOW_REMOTE=1` is also set (for a lab VM), which logs a second warning.
- At every start: audit event `dev_mode_enabled` (with the allow-remote flag), a WARN log line, metric
  `hail_dev_mode 1`.
- Discovery reports `"dev_mode": true`; the console shows a red banner that cannot be dismissed; apps
  show a "development server" banner.
- Production guard: started without dev mode, the server refuses to start while any `dev_seeded`
  account, whatever its name now, still verifies against the password `admin`, and names the account
  and the fix (`hail-server admin reset-password --email <account>`). A development database cannot
  silently become production. Until start-up finishes, the guard included, the API listener answers
  only `/healthz`, `/readyz`, discovery and `/metrics`; every other path gets 503 with
  `Retry-After: 5`, so nobody signs in with `admin` before the guard has run.
- The App Review demo server (ROADMAP §5) runs in production mode with its own reviewer account.

### Tokens and sessions

- Access token: JWT (`typ` `at+jwt`, RFC 9068) signed with Ed25519 (EdDSA, `kid` required, no other
  algorithm accepted), 10 minutes (`tokens.access_ttl_secs`, 60 to 3600), claims `iss`, `sub`, `aud`
  (`hail-api`), `exp`, `iat`, `jti`, `sid`, `client_id` and, for app clients, `did`. The organisation
  is implicit while there is one (S-ADR-7). Every request under `/api/v1` also checks in the database
  that the session, the device and the user are live, so revocation takes effect at once.
- Signing keys: one active Ed25519 key per organisation; the private key lives in the secret store
  (purpose `signing_key`). The server rotates it every `tokens.signing_key_rotation_days` (default 30);
  a retired key verifies tokens only until the last token it signed expires, then it is deleted.
  `hail-server tokens rotate-key` rotates by hand; with `--purge-old --yes` it also drops the retired keys
  at once, which invalidates every token they signed. Other replicas notice within a minute and may sign
  with the dropped key until then; tokens issued in that window stop working and clients refresh again.
- Limits: the token endpoints count failed attempts (`tokens.failed_attempts_per_minute`, default 30
  per client address and client ID) and all requests (`tokens.requests_per_minute`, default 600 per
  address) in memory per replica. The client address is the connection address unless the connection comes
  from a proxy listed in `server.trusted_proxies` (CIDR list, default empty); then the rightmost untrusted
  `X-Forwarded-For` address is used. Request bodies are read for at most 10 seconds. Behind a reverse proxy, set `server.trusted_proxies`; without it every client shares the proxy's address and one failure bucket.
  Without `server.trusted_proxies` every user is also seen from the proxy's address: that network
  becomes known for every account that signs in through it, and the shared name lock of password
  sign-in (below) is in effect switched off.
- Refresh token: 256-bit random, stored as SHA-256 hash, rotated on every use, family reuse detection
  (reusing an old token revokes the whole family and audits it). Sliding 30 days, absolute session lifetime
  180 days. The policy `session_lifetime_days` (1 to 365, merged for the user as in §6) shortens the
  absolute lifetime of sessions that start while it is in effect: the end is fixed when the code is
  exchanged and kept with the session, so a later policy change does not move it. Sign-out revokes it through `/oauth/revoke` (RFC 7009).
  The client forgets the refresh token on sign-out even when revocation fails (no network); that
  failure is reported and means the session stays live on the server until it expires or the device is
  revoked from the admin console.
- Device: created or reused when tokens are issued for an app client; `device_id` returned in the token
  response; mutable data through `PUT /api/v1/me/device` (§12 C-5). Stage 2 adds the device's HPKE key
  and push handle. Stage 3 adds a signing key (P-256, in Secure Enclave / TPM / StrongBox when
  available) and DPoP (RFC 9449), so a copied refresh token is useless elsewhere (§12 C-2).

### Password sign-in

The stage 1 `local` method runs on `/oauth/challenge` (§12 C-3) in two steps: `credentials`
(`username`, `password`) and, while the account must change its password, `change_password`
(`new_password`, `confirm_password`); no code is issued before the change. Names are compared after
NFKC, trimming and lower-casing; passwords after NFKC.

- **Counters.** Failures are counted in the database, so every replica sees the same numbers. Each
  attempt is counted before its password is checked; the count is taken back when the answer turns out
  right or the attempt ends without an answer, so parallel guesses never pass a threshold. A counter
  holds only an HMAC-SHA-256 of the normalised name (and network) under the `signin_failure_key`
  secret, never the name or the address.
- **Per network.** Failures for a name from one network (IPv4 /24, IPv6 /64) have their own counter.
  At `signin.lockout_threshold` failures (default 10) the name is paused on that network for
  `lockout_base_secs` (60 s), doubling with every further failure up to `lockout_max_secs` (15 min).
  A successful sign-in from the network clears its counter.
- **Per name.** After 100 failures for a name within the window, sign-in by that name is blocked for
  networks (/24, /64) with no successful sign-in to the account in the last 90 days. The block lifts
  after 15 minutes without failures, by a password reset by an admin, or by the admin unlock command.
  While it holds, the response is `invalid_credentials`. The numbers are `name_lockout_threshold`,
  `known_network_ttl_days` and `lockout_max_secs`. A network becomes known to a name with a successful
  sign-in from it; each account keeps its `known_networks_per_user` (20) most recent known networks,
  and a request without a client address never comes from a known one. Attempts from a known network
  count only on their network counter, and their success leaves the name counter as it is. The admin
  unlock command comes with the admin API (ROADMAP S11b); it will clear the counters of a name and
  leave its known networks alone. A password reset by an admin clears the name counter and forgets the
  account's known networks; a password change by the user does neither.
- **Quiet window.** A counter starts again from zero once `failure_window_secs` (15 min) have passed
  since both its last failure and the end of its pause. A paused or blocked attempt runs no Argon2,
  changes no counter and answers exactly like a wrong password. Body, status, headers and metrics never
  depend on whether a network is known. The response time does while a name block holds: from an
  unknown network the answer comes at once, without Argon2, from a known one after the full check. Only
  someone sending from that same network sees the difference.
- **Per address.** Each replica answers at most `failed_attempts_per_minute` (20) failed
  `/oauth/challenge` requests per client address and minute, then 429 with `Retry-After`.
- **Hashing.** Argon2id with the configured cost; at most `hash_concurrency` hashes run at once and
  `hash_queue` wait. Beyond that the answer is 503 with `Retry-After: 1` and nothing is counted. A
  stored hash with older parameters is replaced at the next successful sign-in. Unknown names and
  accounts without a password run one Argon2 with the current parameters.
- **Failure key.** `signin_failure_key` is a 32-byte HMAC key in the secret store (purpose
  `signin_failure_key`), created once at the first start by whichever replica gets there first. A new
  key (after the old one was deleted) starts every counter and known network afresh. A key reference
  whose secret is missing stops the start.
- **Lock order.** Every sign-in path takes row locks in this order: `signin_session`, `user_password`,
  sign-in codes, `app_user`, `device`, `session`, `refresh_family`, `event_stream`, `signin_failure`
  (network counter before name counter), `known_network`. A password reset or change takes
  `user_password` first; a code exchange does not touch `user_password`. Every new path, such as admin
  disable and unlock (ROADMAP S11b), must follow this order. `event_stream` rows are taken when an
  event is written: after every row the change itself locks, and in user id order when one transaction
  writes events for several users. The admin API keeps it: a profile edit locks `user_password`, then
  `app_user`; disable locks the `app_user` rows of every administrator in ID order, then the target
  `app_user`, both `for no key update`, then its devices, sessions and refresh families, and
  granting or removing the role `admin` does the same without devices; both read the administrators
  again once these locks are held, because the locking read sees the roles of its own snapshot. The
  target row is never locked `for update` after the administrators' rows: when the target is an
  administrator, that would wait for a key-share lock taken in between, such as the one a reset puts
  on `app_user` while it inserts a first `user_password` row and then waits for the administrators'
  lock to update `app_user`. Unlock locks `app_user`, then the name counter; a reset is the password
  reset above; a device revocation locks `device`, then its sessions; a user creation locks the listed
  `app_group` rows in ID order before it inserts the user, and a membership change locks its
  `app_group` row first. Admin writes outside sign-in: saving a policy layer takes the group or user
  row (key share, through the policy row's foreign key) before the `policy` row; changing or
  reordering sign-in methods locks every `auth_method` row of the organisation in ID order. No sign-in path locks either table.
  Setting or clearing a picture locks the target `app_user` row `for no key update` first and only
  then writes its `user_avatar` row. The Gravatar task stores an answer the same way, then writes
  `profile_changed`; its claim before the fetch writes only the `user_avatar` row, an insert taking
  the key-share lock of its foreign key on `app_user`.
- **Lock order, SIP administration.** The admin routes for SIP servers, accounts and assignments take
  row locks in this order: `sip_server` (`for update` to change or delete a server, `for share` to
  create an account or move one to the server), `sip_account` (`for update`), `assignment`. Inserting
  an assignment only takes the key-share lock the foreign key puts on `app_user` or `app_group`.
  Reordering a user's accounts is the one SIP path that locks `app_user` more strongly: it locks that
  row `for no key update`, which does not conflict with the key-share lock, before the `sip_account`
  rows and the `assignment` rows, each in ID order. Disable and a role change lock the administrators'
  rows and the target row in the same mode, so an assignment insert that holds a `sip_account` row
  never waits for them while a reorder holds one administrator and waits for that `sip_account` row.
  Sign-in touches no SIP row, so these paths never wait in a cycle with sign-in.
- **Lock order, admin API as a whole.** An idempotent creation (`POST` with `Idempotency-Key`) claims
  its `admin_idempotency` row before any other row; the row belongs to one console session and key,
  so only retries of that key wait on it. Admin revocations (device revocation, disable) write
  `device_revoked` and `session_revoked` after the `device`, `session` and `refresh_family` rows, as
  the `event_stream` rule above requires. Deleting a group locks its `app_group` row, then its
  `assignment` rows in ID order, and then deletes its memberships, assignments and policy layer through
  the cascade, waiting for any of those rows another transaction holds. A reorder takes the same
  `assignment` rows in ID order and never locks `app_group`, so the two never wait in a cycle. The other
  SIP writes and the policy writes reach `app_group` and `app_user` only through the key-share lock a
  foreign key takes while a new row is inserted, never after they lock an existing assignment or
  policy row of that group, so they never wait in a cycle with a group deletion either.
  Every update of `app_user`, `app_group`, `device`, `sip_server`, `sip_account`, `assignment`,
  `policy` and `auth_method` moves the row's `version` by one through a trigger; no path sets it.

Settings, section `[signin]`, each also as `HAIL_SIGNIN_<KEY>` (for example
`HAIL_SIGNIN_LOCKOUT_THRESHOLD`):

| Key | Default | Allowed | Meaning |
|---|---|---|---|
| `argon2_memory_kib` | 19456 | 7168 to 262144 | Argon2id memory per hash |
| `argon2_iterations` | 2 | 1 to 10 | Argon2id passes; memory times passes must be 35840 to 1048576 |
| `argon2_parallelism` | 1 | 1 to 16 | Argon2id lanes |
| `hash_concurrency` | number of CPUs | 1 to 256 | Hashes running at once |
| `hash_queue` | 64 | 0 to 10000 | Hashes waiting; beyond it 503 |
| `max_password_bytes` | 1024 | 64 to 4096 | Longest password, in bytes after NFKC; a longer one is refused without hashing |
| `min_password_chars` | 12 | 8 to 128, at most `max_password_bytes` | Shortest new password, in characters after NFKC |
| `failed_attempts_per_minute` | 20 | 1 to 10000 | Failed challenge requests per client address and minute, per replica |
| `lockout_threshold` | 10 | 3 to 1000 | Failures for a name from one network before it pauses |
| `name_lockout_threshold` | 100 | 3 to 100000, at least `lockout_threshold` | Failures for a name before unknown networks are blocked |
| `lockout_base_secs` | 60 | 1 to 3600 | First pause on a network |
| `lockout_max_secs` | 900 | 1 to 86400, at least `lockout_base_secs` | Longest pause on a network and length of a name block |
| `failure_window_secs` | 900 | 60 to 86400 | Quiet time after which a counter starts again |
| `known_network_ttl_days` | 90 | 1 to 365 | How long a network stays known after a successful sign-in |
| `known_networks_per_user` | 20 | 1 to 1000 | Known networks kept per account |

Audit events. All sign-in events carry `method_id`, `client_id`, `signin_session` and, when known,
`client_address`; `username_key` is the base64url HMAC of the name, never the name. Names without an
account leave no event.

| Event | Actor | When | Details |
|---|---|---|---|
| `sign_in_succeeded` | `user:<id>` | A code is issued | `device_id` |
| `sign_in_failed` | `user:<id>` | A failed answer for an existing account, at most 20 a minute per user | `reason`: `wrong_password`, `no_password`, `disabled`, `changed_during_check`; `username_key`, except for `disabled` |
| `sign_in_locked` | `user:<id>` | A counter of an existing account reaches its threshold, at most 20 a minute per user | `locked_until`, `failures`, `scopes` (`network`, `name`), `username_key` |
| `password_changed` | `user:<id>` | The forced change step succeeds | `revoked_sessions`, `forced` |
| `password_reset` | `system` or `user:<id>` | An administrator resets a password | `must_change`, `policy_checked`, `revoked_sessions`, `deleted_codes`, `forgotten_networks` |

### Flow: browser sign-in (stage 1 hosted page, stage 3 OIDC)

1. Client reads discovery, user picks a `browser` method.
2. Client creates PKCE verifier and `state`, opens a listener on `127.0.0.1:<random port>` (RFC 8252
   §7.3) on macOS, and opens the system browser at
   `/oauth/authorize?response_type=code&client_id=hail-desktop&method=<id>&redirect_uri=http://127.0.0.1:<port>/cb&state=...&code_challenge=...&code_challenge_method=S256&device_id=<stored id, if any>`.
   iOS uses `ASWebAuthenticationSession` with a callback scheme; Android (stage 3) Custom Tabs with a
   verified App Link (`https://<server>/app/callback`).
3. Stage 1: the server shows its own password page. It accepts any password method, including
   methods discovery lists with `flow: challenge`; the desktop client uses it for them by default and keeps
   the in-app form only for platforms that cannot open a browser. Stage 3 OIDC: the server, as confidential relying
   party, redirects to the IdP with its own PKCE and nonce; the IdP returns to
   `/oauth/callback/<id>`; the server validates the ID token and maps the identity.
4. The server redirects to the loopback URI with a one-time Hail code; the client exchanges code +
   verifier at `/oauth/token` (form-encoded) and stores the returned `device_id`.

Risks: endpoint-security software blocking loopback listeners (device code fallback in stage 3); IdP
sessions in a browser other than the user's default; phishing servers offering a fake SSO (client shows
the server's domain on every sign-in screen, never opens sign-in URLs on another origin without
displaying it).

#### Hosted sign-in page (stage 1)

`GET /oauth/authorize` takes the query of step 2: `client_id`, `redirect_uri`, `state`,
`response_type=code`, `method`, `code_challenge`, `code_challenge_method=S256` and an optional
`device_id`. Every parameter appears once. The server checks them in this order:

1. `client_id` and `redirect_uri` against the registry below. A missing, unknown or unregistered
   value gets an HTML page (400), never a redirect.
2. `state`: required, 1 to 512 visible ASCII characters. Without it the error goes back without
   `state`.
3. Everything else. Errors go back as a `302` to `redirect_uri` with `error`, `error_description`,
   `state` and `iss` (RFC 6749 §4.1.2.1, RFC 9207): `invalid_request`, `unsupported_response_type`,
   `server_error`, `temporarily_unavailable`.

Registered `redirect_uri` values, compared byte for byte:

| Client | `redirect_uri` |
|---|---|
| `hail-desktop` | `http://127.0.0.1:<port>/cb` or `http://[::1]:<port>/cb`, any port 1 to 65535 without leading zeros, or no port (RFC 8252 §7.3) |
| `hail-ios` | `dev.globalart.hail:/oauth/callback` |
| `hail-console` | `<issuer>/console/callback` |
| `hail-cli`, `hail-android`, others | none: the browser flow is refused |

The answer to a valid query is the sign-in page for the method's first step (200, `text/html`). It
posts back to `POST /oauth/authorize` (`application/x-www-form-urlencoded`) with hidden
`client_id`, `auth_session` and `csrf_token`, then the step's fields. The page keeps no cookie. Each
post needs the latest `csrf_token`, which is single use and replaced on every answer; a post whose
`Sec-Fetch-Site` is not `same-origin` or whose `Origin` is neither absent, `null` nor the issuer's
origin is refused. The page session follows the `auth_session` rules of C-3 and is bound to its
client, `redirect_uri` and `state`; `/oauth/challenge` does not accept it, and the page does not
accept a challenge session.

Answers to a post:
- the next step, or the same step with an error (200, `text/html`); 503 with `Retry-After` and the
  same form when the hashers are busy;
- the code: `303` to `redirect_uri` with `code`, `state` and `iss`;
- a disabled account (after the right password), a session ended by too many failures or a malformed
  secret, and server failures while the step runs: `303` to `redirect_uri` with `access_denied`,
  `invalid_request`, `server_error` or `temporarily_unavailable`;
- an unknown, expired or finished page, a malformed form (400), a used or cross-site form (403), a
  slow body (408), limits (429 with `Retry-After`), and server failures before the step runs (500,
  503): an HTML page, no redirect.

Every response carries `Cache-Control: no-store`, `X-Frame-Options: DENY`,
`Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff` and a CSP with
`default-src 'none'`, the page style by hash, `frame-ancestors 'none'`, `base-uri 'none'` and
`form-action 'self'` plus the origin of the registered `redirect_uri`: `http:` for `[::1]`, which CSP
source expressions cannot name, and the scheme for iOS. `HEAD` answers 200 and starts nothing. A code
from the page is exchanged at `/oauth/token` with the same `redirect_uri` (C-2).

### Flow: Kerberos / SPNEGO (stage 3)

Desktop (silent SSO):
1. Discovery entry carries the SPN (`HTTP/hail.example.com`).
2. Client asks the OS for a Negotiate token for that SPN using the logged-in user's ticket: Windows SSPI
   (`InitializeSecurityContext`, Negotiate package), macOS GSS.framework, Linux system GSSAPI via
   `dlopen` (ticket cache from SSSD or `kinit`).
3. Client posts it to `/oauth/challenge` (`method=ad`, with PKCE as in §12 C-2); the server accepts it
   with its keytab, rejects NTLM tokens inside Negotiate, maps `user@REALM` to a Hail user (identity
   link or directory attribute), and returns a code. Mutual-auth token is checked by the client.

Mobile: iOS only through Apple's Kerberos SSO extension configured by MDM; the client then uses the
browser flow against `/oauth/authorize?method=ad`, which answers `WWW-Authenticate: Negotiate`. Android
has no system Kerberos: recommend OIDC through an IdP that itself accepts Kerberos (Keycloak, AD FS).

Risks: SPN must match the host clients use (TLS terminators and load balancers included); clock skew
over 5 minutes; Linux machines without a ticket cache (method hidden when no credentials, user picks
another); Kerberos code is FFI into system libraries on both sides (risky-area review).

### Identity mapping

Per method: claim used as subject, e-mail and name claims, group claim → Hail groups, JIT creation on
or off, and an optional claim that fills account template variables (e.g. `extension`). Users can have
several identity links (local password + SSO).

## 5. Data model

| Entity | Key fields | Notes |
|---|---|---|
| Organisation | id, name, slug, domains | Exactly one row per installation in stages 1–3 (S-ADR-7). Every row below carries `org_id` |
| User | id, email, display_name, status, attributes (jsonb), must_change_password, dev_seeded | Attributes feed templates |
| Group | id, name, source (local / claim / LDAP) | Many-to-many with users |
| IdentityLink | user_id, method_id, subject | Unique per method + subject |
| AuthMethod | id, type, config (jsonb, secrets encrypted), order, enabled | One row per discovery entry |
| SipServer | id, label, domain, port (null = SRV/NAPTR), registrar, outbound_proxy, force_outbound_proxy, register (on/off), register_expires, transport (auto / udp / tcp / tls), srtp (off / optional / required), allow_self_signed, ca_pins, rport, keepalive, nat (none / stun / ice / turn, urls, credential ref), custom_dns[2], port_ranges (sip, rtp_audio, rtp_video), dial_plan, voicemail number, pai, dtmf, codecs | PBX connection profile. Field set checked against the Bria Solo dashboard, see 6.1 |
| SipAccount | id, sip_server_id, aor, auth_user, display_name, call_display, credential_mode, secret ref, unique_user_per_registration | Concrete line. `credential_mode` is stored per account (not null, default `static`); the SIP server's `default_credential_mode` (added with the admin API, S11b) only seeds new accounts of that server (S-ADR-4). An `edge` account has one `edge.edge_upstream` row (S-ADR-5 amendment E-1) |
| AccountTemplate (stage 3) | sip_server_id, AOR/auth patterns with `${attr}` | Generates accounts from user attributes |
| Assignment | account_id, user_id or group_id, order | Group assignment = shared line |
| Policy | scope (org / group / user), settings (jsonb), locked keys | Merge: org < group < user; locked keys cannot be overridden lower |
| Device | id, user_id, client_id, platform, app/core versions, model, os_version, push handle (stage 2), HPKE public key and suite (stage 2), signing key (stage 3), last_seen, status | One per app installation; revocable, never reactivated (§12 C-5). Its edge credentials (stage 2) are `edge.edge_line` rows, one per account the device uses through the edge |
| Session | id, device_id (null for console sessions), client_id, refresh family, expiry, revoked_at | |
| RelayRegistration (stage 2) | relay URL, server_id, key ref, status, last_ok, last_error | One row; console shows its health |
| DirectorySource (stage 3) | type (internal / LDAP / CardDAV), config, schedule | Synced into DirectoryEntry |
| DirectoryEntry | name, numbers, email, department, photo ref, source | Trigram index for search |
| CallLogEntry (stage 3) | user_id, device_id, direction, remote, account, start, duration, outcome | Synced history |
| QualityReport (stage 3) | call ref, codec, loss, jitter, RTT, MOS estimate, network, audio device | 90-day retention |
| AuditEvent | time, actor, action, target, details | Append-only |
| AdminRole | user_id, role, org_id | Stage 1: `admin`; stage 3: `helpdesk`, `auditor`; stage 4 with multi-org: `superadmin` |

### S-ADR-7. One organisation per installation, `org_id` kept

**Decision.** The schema keeps the `organisation` table and an `org_id` column (with index and foreign
key) on every organisation-owned row. Stages 1–3 run with exactly one implicit organisation, created
by `admin init` (or by dev-mode seeding). Nothing outside the repository layer knows about
organisations: no organisation in URLs, discovery, console navigation or roles. The repository layer
takes the organisation scope from the server's single-organisation context, and the type system makes
a query without a scope impossible to write.

**Why.** The owner's model is self-hosting: one organisation per server. Removing the column now saves
almost nothing (one indexed UUID per row), while adding it later means a migration touching every
table, a change to every query, and a security review of every endpoint, which is the expensive and
risky part of multi-tenancy. Keeping the column but no tenant UI is the cheapest state that leaves
multi-organisation hosting open for stage 4.

**Rejected.** Dropping `org_id` (expensive and risky to retrofit); full multi-tenancy now (per-org
discovery by host name, per-org signing keys, a superadmin console, tenant isolation tests on every
route: real cost, no user who needs it).

**Costs.** One unused dimension in the schema; per-tenant isolation tests are reduced to one rule (no
unscoped query compiles) until stage 4 adds real tenants.

## 6. Provisioning

- `GET /api/v1/me/profile` returns the merged profile with an ETag; the client polls on start, on
  WebSocket `profile_changed` or `resync`, and every 5 minutes (a conditional request, so an unchanged
  profile costs a 304).
- Profile content: schema version, organisation name and branding, merged policy, accounts (SIP server
  settings inlined, `requires`, credential mode, `edge` endpoint for edge accounts in the C-8 grammar,
  never the secret),
  directory and voicemail settings, update channel and allowed version range; stage 2 adds `push`
  (enabled, relay `server_id`); in direct mode (S-ADR-5, amendment) it is `{enabled: true}` without
  `server_id`. Required fields, defaults and per-account tolerant parsing: §12 C-10.
- `user` (optional) holds `display_name` (an empty string when the administrator set none) and `email` of
  the user the access token belongs to, read from that user's `app_user` row and never from the policy
  layers. Nothing else about the user (id, roles, attributes) is delivered. The ETag is a hash of the
  body, so it changes when either value changes and the client sees the change on its next profile fetch.
  The client shows the value and caches it with the profile; both fields are personal data, so they stay
  out of logs, metrics and URLs. An old client ignores the field; a client treats a missing one as unknown.
- Credentials are fetched separately: `POST /api/v1/me/accounts/{id}/credentials` (response shape: §12
  C-8). That keeps the profile safe to cache and log, and makes every secret delivery a distinct
  audited event.
- Policies of note (the names the admin API uses, ADMIN-API §2.8): `manual_accounts` (allow / deny /
  allow_domains / view_only), `offline_grace_days`, `srtp_required`, `codecs.desktop.audio` (in the
  profile the list `codecs.desktop.audio` inside `codecs`), `max_accounts` (`0` is an explicit "no
  limit"), `auto_update` (auto / ask / paused), `allowed_versions` (version bounds such as
  `>=1.0.0, <2.0.0`) and `session_lifetime_days` (§4 "Tokens and sessions"). `recording` (off / on
  demand / always) is a stage 3 key the admin API does not offer yet.
- `manual_accounts` `view_only` keeps existing manual accounts listed and running but refuses adding or
  editing one; removing stays possible. A client older than the value reads it as `deny` (§12 C-10).
- `manual_account_domains` is a list of exact SIP domains. The client compares them case-insensitively,
  IP literals in canonical form, with no wildcards and no suffix matching.
- Policy merge. Layers are applied in this order: organisation, then the user's groups sorted by group
  name and then id (compared byte by byte, so `Zulu` comes before `alpha`, and renaming a group can
  change the result), then the user. A lower layer replaces a key set above it. `null` at a lower layer
  means "inherit". A layer may lock keys (`locked_keys`); a locked key cannot be changed by any layer
  below it, an attempt to do so is ignored and reported to the console, and a lock set by an earlier
  group also binds later groups. A layer may set a key and lock it in the same step. `locked` is a
  reserved key in settings. `codecs` is merged one level deep by context (`desktop`, `mobile_cellular`,
  `mobile_wifi`): a lower layer replaces only the contexts it sets, and each list is replaced as a whole;
  an empty list means "client defaults". Locking `codecs` locks every context, `codecs.<context>` locks
  one. All other keys are merged flat. Values of the wrong shape fall back as described in §12 C-10.
- An account the client cannot apply (server settings that fail validation, an edge account while the
  server has no edge address) stays in the profile as a "needs update" element with only its `id` and
  `label`; raw server settings are never copied into it.
- WebSocket events: `profile_changed`, `session_revoked`, `device_revoked`, `directory_changed`,
  `resync`, `push_test` (stage 2), `call_log_changed` (stage 3). Resumable by last event id (§12 C-9).

#### Event stream

- **Journal.** An event is a row in `event`, written in the same transaction as the change it reports,
  so a rolled-back change leaves no event and a committed one always has its event. Each user has a
  counter in `event_stream`; the event id is the next value of that counter, taken under the row lock,
  so ids of one user are committed in order and without gaps. An insert into `event` sends
  `NOTIFY hail_events` with the user id as the only payload. Events are kept for 24 hours
  (`created_at` is the database clock at the insert, and the age is measured by the same clock); one
  replica at a time deletes older ones every 10 minutes. `data` is a JSON object of at most 4 KiB and
  never carries secrets.
- **Who writes what.** Revoking a session (sign-out, refresh token reuse, code reuse, a new session on
  the same device, password reset or forced change, disabling the user) writes `session_revoked` for
  that session. Revoking a device writes `device_revoked` for that device, then `session_revoked` for
  its sessions. `profile_changed` and `directory_changed` are written through the same store function
  by the paths that change profiles and the directory (admin API, ROADMAP S11b).
- **Audience.** Every event belongs to one user. `session_revoked` is delivered only to streams of
  that session and `device_revoked` only to streams of that device; other events go to every stream of
  the user. Console sessions get no device events.
- **Delivery.** Each replica keeps one connection with `LISTEN hail_events`. This connection is opened
  outside the pool, so a replica uses `database.max_connections` plus one, and it needs a session-level
  connection: directly to Postgres or through a pooler in session mode, never transaction mode, where
  notifications silently stop and only the periodic check below delivers. A notification wakes the
  streams of that user on the replica, and each stream reads its next events from the journal (at most
  64 per read). After the listener reconnects and listens again, every stream rereads. Every 30 s a
  stream also checks that its session, device and user are live and rereads the journal, so a missed
  notification or a revocation made outside the server ends the stream within 30 s. A stream that the
  check closes first reads the journal, so `session_revoked` still comes before 4003 when it was
  written.
- **Handshake.** `Authorization: Bearer` only; a query with `access_token` is 400 `invalid_request`.
  The same checks as every `/api/v1` request apply before the upgrade (401, 400 for the `Hail-Client`
  header). A request with an `Origin` header other than the issuer's origin is 403 `forbidden_origin`;
  native clients send none. A request that is not a WebSocket upgrade is 400 `websocket_required`, 405
  for a method other than GET, 426 with `Upgrade: websocket` when the connection cannot be upgraded; a
  repeated query parameter is 400 `invalid_request`. An unknown, malformed or expired `last_event_id`
  gets `resync` (with `data.reason` `unknown_last_event_id` or `expired_last_event_id` and the current
  last id) before the stream continues.
- **Limits per replica.** 2 streams per session, 10 per user (429 `too_many_connections` with
  `Retry-After: 5`), 10 000 in total and none while shutting down (503 `unavailable`). Clients send no
  data messages; frames and messages from the client are limited to 4 KiB.
- **Liveness and slow clients.** The server pings every 30 s and closes a stream 70 s after the last
  frame it received from the client. Until then a dropped stream keeps its place in the limits. A frame
  that the client does not take within 10 s ends the stream: the server holds at most one read of the
  journal and 64 KiB of outgoing frames per stream, never a growing queue. The client reconnects with
  its last event id and loses nothing that is still kept.
- **Close codes.** 4001 when the access token expires (at its `exp` plus the 30 s clock leeway the API
  accepts), 4003 after `session_revoked` or when the periodic check finds the session, device or user
  no longer live, 1001 on server shutdown and idle timeout, 1003 for a data message from the client,
  1008 for a client that does not keep up, 1009 for a frame over the limit, 1011 when the journal
  cannot be read. Shutdown closes every stream with 1001 before the database pool closes, within
  `server.shutdown_timeout_secs`.

### 6.1 SIP profile field reference (from the Bria Solo dashboard)

Source: the vendor's hosted account dashboard (`solo.softphone.com/dashboard`), viewed first-hand on a
trial account on 2026-12-02; screenshots are kept outside the repository because they show account
data. It is the closest existing example of "SIP settings live in an account on a server and reach
every client", which is the Hail model, so its form is used as a completeness checklist. Names below
are Hail's own. Phases are expressed as ROADMAP stages.

| Dashboard setting | Hail field | Phase | Note |
|---|---|---|---|
| Service label | `SipServer.label` | Stage 1 | |
| Domain, Port (Auto) | `domain`, `port` | Stage 1 | Empty port means SRV/NAPTR lookup |
| SIP username / call extension | `SipAccount.aor` user part | Stage 1 | |
| Authorization username | `SipAccount.auth_user` | Stage 1 | Differs from the AOR on many PBXs |
| SIP/voice password | secret, never in the profile | Stage 1 | Delivered by the credentials endpoint (S-ADR-4); masked in the console |
| Call display (optional) | `SipAccount.call_display` | Stage 1 | |
| SIP proxy (optional) | `outbound_proxy` | Stage 1 | |
| Register with domain and receive calls | `register` | Stage 1 | Off means an outbound-only line |
| Transport: automatic / UDP / TCP / TLS | `transport` | Stage 1 | Automatic follows NAPTR priority |
| SRTP | `srtp` | Stage 1 | Policy `srtp_required` overrides |
| Self-signed certificate support | `allow_self_signed` | Stage 1 | Admin-only and off by default; `ca_pins` is the preferred way (§12 C-7) |
| Registration time (3600) | `register_expires` | Stage 1 | |
| rport, keep-alive | `rport`, `keepalive` | Stage 1 | See DESIGN §5 for the defaults |
| Voicemail number | `voicemail_number` | Stage 1 | MWI works without it |
| Firewall method (none, server URL, user, password) | `nat` | Stage 1: none and STUN; stage 2: TURN; stage 3: ICE | TURN credentials are issued per device |
| Custom DNS server 1 and 2 | `custom_dns` | Stage 3 | Needed for PBXs reachable only through split-horizon DNS |
| Force outbound proxy on all requests | `force_outbound_proxy` | Stage 3 | |
| Dial plan (free text with a syntax of its own) | `dial_plan` | Stage 3 | Ordered rules: pattern, replacement, action. Use cases: outside-line prefix, emergency numbers, short extensions. Syntax is decided in the dial-plan slice |
| Restrict port ranges for SIP, RTP audio, RTP video | `port_ranges` | Stage 3 | For firewalled sites |
| Service needs a different username per registration | `unique_user_per_registration` | Stage 3 | A service that issues a separate SIP username (and optionally password) for each device; needs a per-device credential pool. A PBX that limits registrations per extension is fixed on the PBX (max contacts), not by this field. |
| DTMF delivery (RFC 2833 by default) | `dtmf`: rfc2833, info, inband | Stage 1 | |
| P-Asserted-Identity header | `pai` | Stage 3 | |
| Show SIP domains in the UI | policy `show_sip_domains` | Stage 3 | |
| Codec lists: Desktop, Mobile cellular, Mobile Wi-Fi; at most 5 audio codecs; video list | policy `codecs.{desktop, mobile_cellular, mobile_wifi}.{audio, video}`, ordered | Stage 1 for desktop; stage 2 for the mobile lists | Per-network lists let admins keep cellular on Opus and G.711 only. Hail ships no G.729 (FEATURES §3) |
| Up to 5 voice services per user | policy `max_accounts` | Stage 1 | Default unlimited; the vendor limit is a plan limit |
| Up to 3 devices; unregister allowed 14 days after first use | policy `max_devices`, `device_unregister_cooldown_days` | Stage 3 | Licence enforcement in the reference product; optional in Hail, default off |
| "Restart or re-login to apply changes" | none | Stage 1 | Hail applies profile changes live through `profile_changed` |

### 6.2 SIP server check

The console asks the server to check a SIP server (ADMIN-API §2.5, decision 24): what each transport
answers and which one the apps will use. The apps register straight with the PBX, so a server that
answers the apps' transport with `403` while another transport works (the case that started this check:
`auto` means TLS in the apps, and the PBX refused TLS while Zoiper worked over UDP) is otherwise
invisible to the administrator. The crate `hail-sipcheck` does the work; it has no SIP stack and no
native code.

- **Resolution.** With a port: the A and AAAA records of the domain, both asked for, nothing else.
  Without: SRV for `_sip._udp`, `_sip._tcp` and `_sips._tcp`, and NAPTR for information only; a
  transport without SRV records uses the domain on 5060 (UDP, TCP) or 5061 (TLS). Names are looked up as absolute names, so no
  search domain applies. At most 8 host and port pairs, taken in turn from each transport in SRV order,
  and 4 addresses each; resolution stops after 5 seconds. SRV targets that are not plain host names and
  port 0 are dropped. An IPv4 literal domain is used as it is.
- **Guard.** Every address is checked once, after resolution and before any packet: loopback,
  unspecified and `0.0.0.0/8`, RFC 1918, CGNAT `100.64.0.0/10`, link-local `169.254.0.0/16` (the cloud
  metadata address included), `192.0.0.0/24`, benchmarking `198.18.0.0/15`, documentation ranges,
  multicast, `240.0.0.0/4` with the broadcast address, IPv6 `::/64` (IPv4-compatible forms included),
  `100::/64`, `2001::/23`, `2001:db8::/32`, `2002::/16`, `3fff::/20`, `fc00::/7`, `fe80::/9`, `ff00::/8`
  and `64:ff9b:1::/48`; IPv4-mapped and NAT64 (`64:ff9b::/96`) addresses are judged by the IPv4 address
  inside. A refused address is reported as `blocked_by_guard` and never contacted. The connection goes
  to the address that was checked; the name is not resolved again, so DNS rebinding cannot move it.
  `[admin] sip_check_allow_private` switches the guard off for lab installations (§10).
- **Requests.** Per address and transport: `OPTIONS sip:<domain>`, then a `REGISTER sip:<domain>` from
  `hail-check-<8 random hex digits>@<domain>` with a Contact for that user and `Expires: 0`, never `*`,
  and no credentials, so even a misconfigured registrar keeps no binding. UDP sends each request once
  and repeats it after 500 ms and 1 s more, waiting 3 s in all, from one socket; TCP and TLS open a
  connection per request, TCP within 3 s and TLS with its handshake within 4 s, and wait 3 s for the
  answer; when the first connection fails, the `REGISTER` reports the same outcome without a second try.
  Up to 8 addresses are checked at once and a whole check ends within 15 s. An answer must be at most
  8 KiB, start with a valid status line and carry the Via branch, Call-ID and CSeq of the request, or it
  is `invalid_response`; `1xx` answers are skipped. Only the status code is kept: no reason phrase, no
  header such as `Server`, no body.
- **Classes.** `REGISTER`: `401` and `407` are `challenge` (a live registrar), `2xx` is `open_registrar`
  (it accepted a registration without a password), `403` is `forbidden` (also a refused transport),
  `404` is `unknown_user`, `5xx` is `server_error`, the rest is `other`. `OPTIONS`: `2xx` is `alive`.
- **TLS.** A verifier wrapped around the rustls web PKI checks with the system roots (rustls native
  certificates; the server image has the Debian CA bundle) records a verdict and lets the handshake go
  on, so the SIP answer is still seen: `valid`, `name_mismatch`, `expired`, `not_yet_valid`,
  `untrusted_issuer`, `self_signed`, `pin_mismatch` or `handshake_failed`. The certificate must name the
  SIP domain (RFC 5922), also behind SRV. With `ca_pins` the system roots are not used: the chain must
  lead to a presented certificate whose key matches a pin, or the leaf itself must match; a pinned CA
  certificate that merely travels in the chain proves nothing. `accepted_by_policy` is true for `valid`,
  and for `self_signed` when `allow_self_signed` is set. Handshake signatures are still verified.
- **Result.** The apps use the configured transport, and TLS for `auto` (the client maps `auto` to TLS
  and offers SRTP only over TLS). `overall`, `advice` and their rules are in ADMIN-API §2.5.
- **Limits and audit.** 6 checks per administrator in any 60 seconds (`[admin] sip_check_per_minute`)
  and 2 at once per organisation, kept in the memory of each replica: with N replicas the limits are N
  times larger and a restart clears them. A started check runs in its own task, so a console that
  disconnects does not stop it before it is audited as `sip_server.checked` with codes and counts only.

### S-ADR-4. SIP credentials

**Decision.** Three credential modes per account; the admin chooses per SIP server.

| Mode | Stage | Device receives | Revocation |
|---|---|---|---|
| `static` | 1 | The PBX password | Server stops delivering; device wipes it. A copied password stays valid until rotated at the PBX |
| `edge` | 2 | Only a per-device digest credential for the Hail edge; the PBX password stays on the server, the edge holds only its HA1 | Revoke the device (or disable the user, or remove the assignment): the line's next REGISTER or INVITE is refused, its contacts stay up to 600 s and its calls go on. Sign-out, refresh-token reuse and password resets end sessions only and leave the line valid (amendment E-1 to S-ADR-5) |
| `ephemeral` | 3 | Time-limited HMAC credentials (Kamailio `auth_ephemeral` style), refreshed through the API | Expiry (default 12 h) |

PBX-native per-device endpoints through adapters (FreeSWITCH `mod_xml_curl` directory, Asterisk
realtime, Kamailio subscriber table) are stage 4.

At rest on the server, secrets are encrypted with AES-256-GCM under a data key wrapped by a key
encryption key from a file or environment variable (KMS in stage 4); `hail-server keys rotate`
re-wraps. Admins can write but never read SIP passwords. On the device, secrets live only in the OS
store (DESIGN ADR-6). Recommendation in the admin guide: `edge` for mobile and for any PBX that only
supports static passwords. In stage 1 only `static` exists, so the macOS app holds PBX passwords in the
Keychain; the admin guide says this plainly.

**Writing a SIP password (S11b).** The secret store and the account rows are separate statements, so a
change runs in this order: the new password is stored as a new secret, then one transaction points the
account at it (and writes the audit event), and only after that transaction commits is the replaced
secret deleted. When the transaction fails, the new secret is deleted in the same request; when the
commit outcome is unknown, both secrets are kept. Deleting an account deletes its secret after the
account row is gone. The work runs in its own task, so a client that disconnects does not stop it
halfway. A failure of one of these deletions, or a crash between the steps, leaves a secret that no
account points to; it is logged without its reference and holds nothing a reader of the database can
use without the key encryption key.

### S-ADR-5. Mobile push: Hail edge + push relay run by the app publisher

**Problem.** iOS gives a suspended app no network; the only wake-up is a PushKit VoIP push, which must
immediately become a CallKit call. A SIP PBX cannot send APNs/FCM pushes. One store app (published by
the project owner from his own Apple and Google accounts) serves every self-hosted server, and only the
publisher holds the keys that can push to it. The reference product solves this with a vendor push
server that registers to the PBX on the device's behalf and stores the user's account configuration.

**Decision, part 1: the edge (organisation side).**
1. **Hail edge** (Kamailio, pinned version, one fixed configuration shipped in the image; amendment E-1
   below) runs next to the organisation's Hail server. For every edge-enabled account it keeps one upstream REGISTER to the PBX
   (Contact = edge), acts as registrar for the user's devices (digest with per-device edge credentials),
   and forks incoming INVITEs to all of them. All devices of an edge-enabled account register through
   the edge, so the PBX sees exactly one contact and no registration-mode settings exist.
2. **Wake-up.** When an INVITE arrives and a device has no live flow, the edge suspends the transaction
   (Kamailio `tsilo`/`tmx`) and calls `hail-server` over HTTP; the server sends a push through the relay;
   the app reports the call to CallKit, connects to the edge over TLS, registers, and the edge appends
   the new branch to the waiting transaction. Hold time is configurable (default 25 s).
3. **iOS rules.** VoIP pushes are sent only for real incoming calls. Call-cancelled and profile updates
   go as standard pushes. If the device connects and the call is gone, the app ends the CallKit call as
   remotely ended.
4. **Android (stage 3).** FCM high-priority data messages, then Core-Telecom incoming call with
   full-screen intent. No-Google devices: opt-in persistent connection mode; UnifiedPush in stage 4.

**Decision, part 2: the relay (publisher side).** `hail-push-relay` (MIT, in the Hail repository) runs
on the owner's infrastructure at an address compiled into the store apps. APNs keys and FCM service
credentials exist only there.

- **Server registration.** Push is off until an admin enables it in the console and accepts the
  relay's terms. The server then generates an Ed25519 key pair (private key encrypted under the KEK)
  and calls `POST /v1/servers` with the public key, its Hail version and an optional admin contact
  e-mail. The relay returns a `server_id` and the server's quotas. Every later request is signed over
  method, path, body hash, timestamp and nonce; the relay accepts a 60 s window and remembers nonces for
  5 minutes. Key rotation is a request signed by the old key; deregistration deletes the record.
- **Device handles.** The app obtains its PushKit (or FCM) token and sends it to the relay
  (`POST /v1/handles`) together with the `server_id` from its profile. The relay returns an opaque
  handle: the token, platform, app ID, `server_id` and issue date sealed with the relay's own AEAD key.
  The relay keeps no handle table. The app gives the handle and its HPKE public key to its Hail server
  (`PUT /api/v1/me/device`, §12 C-5). A handle is valid only in requests signed by the `server_id`
  sealed inside it, so a server cannot use another server's devices. The app refreshes the handle when
  the token changes and at least monthly; handles older than 90 days are rejected.
- **Notifications.** `POST /v1/notify` carries handle, kind (`call`, `cancel`, `update`), TTL, collapse
  ID and a ciphertext of at most 3 KB, HPKE-encrypted (RFC 9180, suite in §12 C-7) by the Hail server
  to the device key. Only `call` becomes a VoIP push. The app decrypts caller name and number on the
  device.
- **Limits and abuse.** Defaults: 20 call pushes per handle per hour; 300 pushes per minute and 50,000
  per day per server; 10 % of that during a server's first 7 days; 429 with `Retry-After` above the
  limit. A server whose requests produce more than 20 % invalid-token errors from APNs/FCM is suspended
  automatically. The owner can block a `server_id` with the relay's admin CLI and raise quotas on
  request. A stolen raw device token could be bound to an attacker's server; App Attest / Play
  Integrity on handle creation closes this in stage 4.
- **What the relay sees and keeps.**

| Data | Seen | Stored | Retention |
|---|---|---|---|
| Server registration: `server_id`, public key, Hail version, optional contact, quota, status | Yes | Yes | Until deregistered or 180 days without traffic |
| Device push token, platform, app ID | Yes, inside the handle while sending | No | — |
| Per-server daily counters (pushes, errors) | Yes | Yes | 30 days |
| APNs/FCM error records (`server_id`, status code, time) | Yes | Yes | 7 days |
| Client IP addresses | Yes | Reverse-proxy access log only | 24 hours |
| Payload ciphertext, size, timing | Yes | No | — |
| Caller names, numbers, SIP accounts, PBX addresses, user identities, server URL | Never | — | — |

  The privacy policy for the store apps (ROADMAP P1) states this table.
- **Relay unreachable.** The server probes the relay every 60 s and records each failed notify. The
  console shows a banner "Push relay unreachable since <time>: iOS devices receive calls only while the
  app is open"; an audit event and metric `hail_push_relay_up 0` are written; a webhook alert follows in
  stage 3. The edge stops waiting for devices it cannot wake and answers such INVITEs at once with
  480, so the PBX's voicemail or fallback routing works. Apps show the degraded state on the device
  health screen. Everything else on the server keeps working; desktop clients are unaffected.
- **Relay shut down for good.** Every self-hosted installation keeps working, but the store iOS app
  receives calls only in the foreground and Android falls back to the persistent-connection mode. The
  official app cannot be pointed at another relay: only the publisher's keys can push to it, and its
  relay address is compiled in, never taken from a server profile (which also stops a hostile server
  from collecting device tokens).
- **Own relay for forks.** Supported and documented: a fork builds the apps under its own bundle ID with
  its own APNs/FCM credentials and relay address, and either runs its own `hail-push-relay` or sets
  `push.mode = direct` in `hail-server`, which embeds the same sender code and pushes to Apple and Google
  with no relay at all.

**Why.** Works with any PBX that accepts a registration, without RFC 8599 support at the PBX; the
organisation's PBX passwords never leave its infrastructure; the publisher's relay sees no call content
or identities and holds almost no state. Kamailio already has the needed primitives (`uac` remote
registrations, `tsilo` transaction suspension, digest auth, TLS, WebSocket) and decades of production
use.

**Rejected.** RFC 8599 at the PBX (Asterisk lacks it; even where scriptable, the PBX would still need
the publisher's keys); a Rust edge now (Rust SIP proxies not proven, see DESIGN ADR-1; revisit after
stage 3); persistent background sockets on iOS (not allowed since PushKit became mandatory); a central
push server holding organisations' SIP accounts (contradicts self-hosting and privacy).

**Costs.** Kamailio config is a second language in the repository and needs its own integration tests;
`uac` remote registration needs a credential for the upstream in the edge's tables: the HA1 of the
account's PBX credentials, not the password (amendment E-1), readable only through views by a separate
database role; the owner personally operates and pays for the relay, answers
abuse reports, and is the data controller for the relay data above; if the relay goes down, background
calls on iOS stop for every installation using the store app.

**Amendment (2026-12): direct mode first.** The first supported push mode is `push.mode = "direct"` on
the publisher's own server, not the relay. The publisher also runs the only server that needs push
today, so `hail-server` holds the publisher's APNs key (the `.p8` file, mounted as a secret file) and
sends VoIP pushes to Apple itself through the `hail-push` crate. The relay above stays the design for
servers run by anyone else and is not built yet; until it ships, the store app gets push only from the
publisher's servers. Direct mode is no longer only "for forks".

- **Handles.** In direct mode the app sends its raw PushKit token as the handle
  `apns:<sandbox|production>:<64 lowercase hex characters>` (§12 C-5), and only to issuers on a
  build-time allow-list, so a server outside that list never learns a raw token. The HPKE key is
  registered as today and unused until sealing ships.
- **What leaves the server toward Apple.** Per push: the device token (in the request path), an ES256
  provider token signed with the key (key ID, team ID, issue time; reused for 40 minutes, never logged),
  `apns-push-type: voip`, `apns-topic: <bundle ID>.voip`, `apns-priority: 10`, `apns-expiration` = now
  + the hold time (25 s by default), and the payload
  `{"hail":{"v":1,"k":"call","w":"<wake id>","a":"<account id>","t":<milliseconds since the epoch>}}`.
  The wake and account ids are opaque UUIDs: no caller name or number, SIP address, user, organisation or
  server URL reaches Apple. The lock screen shows a generic caller until the INVITE arrives.
- **Failures.** APNs 410, `BadDeviceToken` and `DeviceTokenNotForTopic` mean the token is no longer
  valid: the server clears the push registration of every device that holds that token, so
  `push_registered` turns false until the app registers again. 429 and 5xx are retried once, then
  reported, except 429 `TooManyProviderTokenUpdates`. A provider token APNs refuses as expired or
  invalid is replaced on a later push, but never sooner than 20 minutes after it was made, Apple's
  minimum between provider token updates. Every attempt writes `push_sent` or `push_failed` to the audit log with the device,
  account and wake ids, the environment and the APNs status and reason, never the token. Error messages
  and logs carry neither the device token nor the provider token nor the response body.
- **Test.** `hail-server push test --device <id>` sends one VoIP push with a new wake id to that device
  and prints only the outcome. It refuses to run unless `push.mode` is `direct`.
- **Threat.** Whoever controls a server holding the key can send VoIP pushes to every store-app token
  it knows: the tokens its own devices registered and any token obtained elsewhere. Each push rings
  CallKit on that phone with a generic caller, and iOS throttles an app whose pushes it considers abused,
  so a stolen key is a nuisance and denial-of-service risk for every store-app user, not a data leak
  (the push carries nothing and reads nothing). The key never leaves the publisher's servers; on
  compromise the publisher revokes it in the Apple developer account and mounts a new one. Third-party
  servers get no key.

**Amendment (2026-12): edge E-1, what was built.** The first edge (`edge/`, `edge/README.md`) differs
from part 1 above in these points; part 1 stays the target for wake-up (E-2).

- **No generated configuration.** The image (`docker.io/globalartltd/hail-edge`, the unmodified upstream
  Kamailio 6.0.9 image pinned by digest plus Hail's files) carries one fixed `kamailio.cfg`; a deployment
  sets only environment values (domain, addresses, database URL, PBX source blocks, RPC listener, the
  connection cap per source address). Everything per account or per device is a database row the server
  writes and the edge reads at request time.
- **Views, not tables.** The server owns `edge.edge_line` and `edge.edge_upstream` (migration
  `0020_edge.sql`); the role `hail_edge` reads only the views `edge.subscriber`, `edge.line` and
  `edge.uacreg` and the table `edge.version`. A line is visible only while its device is active, the
  device's user is active, the account is assigned to that user (directly or through a group), the account
  is in `edge` mode and its upstream row is active, so revoking, disabling or unassigning refuses the line's
  next REGISTER or INVITE without a call to the edge. Contacts the line already holds stay until they
  expire (600 s at most) and its calls go on.
- **Revocation path.** A sign-out of the app, the reuse detection of a refresh token and a password change
  or reset end the device's sessions but leave its `device` row active, so its edge lines stay valid after
  them. Revoking the device is the way to cut its lines off; the server slice SRV-E3 will tie line
  credentials to the device lifecycle.
- **Secrets as files.** The database password (a `pgpass` file), the TLS key and certificate, the CA lists
  and the RPC token reach the edge as Podman secrets mounted under `/run/secrets`; no secret is in the
  environment or in the image.
- **HA1 for the upstream.** `edge.edge_upstream` stores `md5(auth_username:realm:password)` of the
  account's PBX credentials, never the password; the PBX password stays in the server's secret store.
  The edge can still register and answer challenges for that realm with it, so the HA1 is as sensitive
  as the password for this PBX.
- **UDP to the PBX only.** `edge.edge_upstream.transport` takes `udp` only: TLS 5061 is always a device,
  so calls from a PBX over TLS could not be told from device requests. TLS to the PBX, with a host name
  check, is a later slice.
- **Answers on failure.** A PBX call for an account with no line, or no registered line, gets 480 at once
  (nothing waits for a wake-up yet). A call of a line whose PBX challenge the edge cannot answer (a second
  challenge after the one it answered with the HA1, or one it cannot answer at all) gets 502 Bad Gateway, so
  the PBX's realm and challenge never reach a device; the same holds for a PBX challenge of a line's
  in-dialog request. A digest check that cannot read the database gets 503 with `Retry-After: 30`.
- **Forking.** A PBX call has at most 30 branches (`max_branches`, Kamailio's maximum): one per line of the
  account and one per further contact, so 15 devices that hold two contacts each. Lines and contacts past
  that are not called, and the edge logs a warning. A 6xx from one line, 603 Decline included, ends the call
  for every line, as RFC 3261 section 16.7 requires of a forking proxy.
- **Dialogs.** In-dialog requests are tied to their dialog by Call-ID and both tags, not by the `Route` a PBX
  sends back, so a PBX that rewrites or drops the edge's `Record-Route` still ends its calls and frees their
  slot of the call cap. A `BYE` frees the slot when the edge accepts it, before its relay has succeeded; a
  `BYE` in an early dialog frees nothing, the slot goes with the final answer to the INVITE. On UDP and TCP
  5060 a request from outside the PBX set is refused before any transaction or dialog is looked at. The original From of a line's call stays in the edge's dialog memory
  instead of a `Record-Route` parameter the PBX could decode.
- **Single instance.** One edge per organisation. Contacts and dialogs live in memory; a restart drops
  them and the phones register again. The two-instance edge HA once planned in section 10 is withdrawn.
- **RPC with a bearer token.** The server reaches the edge's JSON-RPC over HTTP on a private listener
  with a bearer token from a secret file (the Podman secret `hail-sip-edge-rpc-token`, mounted at
  `/run/secrets/rpc_token` in the edge and, with the server slice, in the server; never an environment
  value), for a fixed allow-list: `uac.reg_refresh`, `uac.reg_unregister`, `uac.reg_remove`, and the read-only
  `uac.reg_info` and `ul.lookup` with filtered answers. `GET /metrics` on the same listener, behind the
  same token, serves Prometheus metrics.

## 7. Directory and contacts

- Stage 1: internal directory built from the organisation's users and their account extensions;
  `GET /api/v1/directory?q=&limit=&cursor=` with prefix and trigram search, behind the same bearer
  token and `Hail-Client` checks as `/api/v1/me/*`.
- **Entries.** One per active user: `id` (the user id), `name` (display name, else e-mail),
  `email`, `department` (the user attribute `department` when it is a string) and `extensions` (the
  user part, up to the first `;` or `:`, of every `sip:` or `sips:` AOR with exactly one `@` assigned
  to the user directly, in assignment order; a password or user parameters in the AOR never show).
  Disabled users never appear; lines assigned through a group are not listed. Nothing else leaves the
  server: no AOR domain, authorisation user, status, roles or other attributes.
- **Matching.** `q` is normalised to NFC, trimmed, and inner whitespace collapses to one space; it
  may have at most 64 characters and no control characters. An empty `q` lists everyone. One or two
  characters match the start of a word of the name, e-mail or department, or the start of an
  extension. From three characters the name, e-mail and department also match by `pg_trgm` word
  similarity (operator `<%`, threshold `pg_trgm.word_similarity_threshold`, default 0.6); extensions
  match only by prefix. Case is folded by the database's `lower()`, so the database needs a UTF-8
  locale (`LC_CTYPE`, as in the upstream image): under the `C` locale only ASCII letters fold and
  `ОЛЬГА` no longer finds `Ольга`. Stored text is compared as stored: a name kept decomposed (NFD,
  for example from an outside source) does not match the NFC query. `%`, `_` and `\` are plain text.
- **Order and pages.** Rank first (0 for a prefix match, otherwise 100 minus the word similarity in
  percent), then the lower-cased name (its first 64 characters), then the id. `limit` is 1 to 50,
  default 20. `next_cursor` is opaque and present while more entries follow; a page continues after
  the last entry of the previous one, so entries added between pages never shift the others (an entry
  renamed meanwhile may show twice or not at all). Refusals are `application/problem+json`: 400
  `invalid_request` (repeated or malformed parameter, `q` too long or with control characters,
  `limit` out of range), 400 `invalid_cursor`, 429 `rate_limited`, 503 `unavailable`. Responses
  carry `Cache-Control: no-store`.
- **Cost.** Every page reads and sorts all matches, not only the entries it returns: a search with
  `q` finds them through the trigram indexes, while an empty `q` reads every user of the organisation
  and costs O(N) per page (about 170 ms for 20 000 users on a heavily loaded test machine, not
  measured on production hardware). Names and departments have no length limit yet, so a page of 50
  entries is as large as the stored strings.
- **Limits per replica.** 120 searches per user per minute in fixed one-minute windows kept in the
  memory of each replica, for at most 10 000 users at a time; with N replicas a user spread over them
  gets up to N times the limit, and a restart starts the windows afresh. Over the limit, and for a user
  not tracked yet while the table is full, the answer is 429 with `Retry-After` until the window (or
  the oldest window) ends; a tracked window is never dropped before it ends. Not configurable yet.
- **Privacy.** `q` is a bound parameter: it reaches neither the logs nor the metrics, which label
  requests by route.
- **Events.** `directory_changed` is not written yet. Creating the first administrator and disabling a
  user change what the directory shows but write no such event (disabling writes only
  `session_revoked`); the admin API (S11b) is to write it.
- **Pictures.** An entry carries `avatar`, an opaque token, when an administrator has set a picture
  for the user, or, with Gravatar on (below), when the server holds the user's Gravatar picture; the
  profile's `user` carries the user's `id` and `avatar` the same way. An uploaded picture always wins.
  `GET /api/v1/users/{id}/avatar?v={token}`, behind the same bearer token and `Hail-Client` checks,
  answers the 256 x 256 JPEG of an active user of the organisation with `ETag`,
  `X-Content-Type-Options: nosniff` and `Content-Security-Policy: default-src 'none'`.
  `Cache-Control` is `private, max-age=31536000, immutable` when `v` is the current token of an
  uploaded picture and `private, max-age=86400` otherwise, which includes every Gravatar picture; a
  matching `If-None-Match` gets 304. No picture, a disabled
  user, a user of another organisation and a malformed id all get the same 404 `avatar_not_found`
  with the same headers: `Cache-Control: private, max-age=86400` when the URL has no `v` parameter and
  `private, max-age=60` when it has one. The route has its own limiter counter, apart from searches:
  600 requests per user per minute per replica, 429 `rate_limited` above that. Setting or clearing a
  picture writes `profile_changed` for the user. The admin routes `GET`, `PUT` and
  `DELETE /api/v1/admin/users/{id}/avatar` ([ADMIN-API.md §2.3](design/ADMIN-API.md#23-users)) have
  no request limit on `GET` and `DELETE`. `PUT` takes a body of at most 2 MiB and counts against 30
  uploads per administrator per minute per replica; every `PUT` that passes the content type check
  spends one, including those that end in 404, 413 or 422. A `PUT` is checked for its content type
  (415), then the limit (429), then the user (404), before its body is read. The 404 of all three
  routes is `no-store` like every other admin answer.
- **Gravatar.** `[avatars] gravatar` (default false, `HAIL_AVATARS_GRAVATAR`, `true` or `false`, also
  `1` or `0`) shows the Gravatar picture of users who have no uploaded picture. The server fetches it
  and serves it through the route above; the apps never contact gravatar.com and do not read the
  switch. Privacy, stated plainly: Gravatar (Automattic) then sees the server's IP address, the
  `User-Agent` `hail-server/<version>` and the SHA-256 of each active user's trimmed, lower-cased
  e-mail address: once a day per user while Gravatar answers, every 10 minutes while the fetches for
  that user fail, and again after the user's address changes. Hashes of corporate addresses can be
  reversed by guessing. Turning it on is the operator's data-sharing decision for the whole
  installation, and the operator owns the egress: the server needs outbound HTTPS to `gravatar.com`,
  and it honours `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY` from its environment. Only `http://` and
  `https://` proxy URLs work (no SOCKS). The certificate is checked against the system roots, which
  `SSL_CERT_FILE` or `SSL_CERT_DIR` replace, so a proxy that inspects TLS needs its CA given there;
  when no root certificate can be loaded, `serve` stops at startup with `cannot set up Gravatar`. Off
  means no `g` tokens and no request to Gravatar.
  - Request. `https://gravatar.com/avatar/{sha256}?s=256&d=404&r=g`; the host is fixed in the code and
    no setting, request or answer can change it. Redirects are not followed, the request times out
    after 3 s, at most 1 MiB is read, and the answer must carry a single `Content-Type` of
    `image/png`, `image/jpeg` or `image/webp`. The bytes then go through the same pipeline as an
    upload (sniffed against that type, decoded under the same limits, re-encoded as a 256 x 256 JPEG)
    and are stored as the user's `gravatar` row with its token `g` + 16 hex of the e-mail hash. Only
    ASCII letters are lower-cased; stored addresses are already lower case.
  - Schedule. Every replica runs a background task, started with the server and stopped at shutdown,
    that every 10 seconds takes up to 20 active users without an upload whose row is missing, was
    checked more than 24 hours ago, failed more than 10 minutes ago, or belongs to an earlier e-mail
    address; users without a row come first, then user id order, so failing users do not hold back
    the ones never tried. At most 4 fetches run at once and at most 120 start per minute per
    replica; a 429 pauses every fetch of the replica for its `Retry-After` in seconds (1 minute when it
    is absent or not a number of seconds, at most 1 hour). Before each fetch the task claims the row
    in the database, so no two replicas or passes fetch the same user together; a fetch cut short by a
    restart counts as failed. The first pass after the switch is turned on works through the users in
    the same order within these budgets, and a restart resumes from the table.
  - Answers. Only a 404 says that the user has no picture: it removes a stored one and is remembered
    for 24 hours. An answer that is not a usable picture (a 3xx, another 4xx, another type, too large,
    refused by the pipeline) keeps a picture already stored for the same address, and its token, and
    is checked again in 24 hours; a user with no such picture is remembered as "no picture" for 24
    hours. Both are logged by user id and a fixed reason only. A timeout, a connection error, a 5xx
    or a busy pipeline is retried after 10 minutes and also keeps a stored picture. A pass with
    failures logs one warning with the counts and the kind of the first failure (`timed out`,
    `connection failed` or `request failed` with the error chain, the status, or the pipeline error),
    never the address, the URL or a hash. A picture older than 24 hours is still served until a fetch
    replaces it.
  - Tokens. Tokens, profiles and the picture route read only the database and never wait for
    Gravatar. A user without a row has no token until the first fetch. A stored picture yields a token
    only while it belongs to the current e-mail address, so an address change hides it at once and the
    picture of the new address appears after its fetch. Each change the task makes to what a user's
    token serves, a new or removed token or new bytes under the same token, writes `profile_changed`
    in the same transaction as the row; new bytes keep the token and get a new `ETag`, and the same
    bytes again write nothing. Turning the
    switch off or on changes tokens without events; clients see it at their next profile revalidation.
    Stored Gravatar rows stay in the table while the switch is off and are not served.
  - Console. The admin user view and `GET /api/v1/admin/users/{id}/avatar` show uploaded pictures
    only.
- Stage 3: LDAP/AD sync and CardDAV import as `DirectorySource`s run by the server; clients never hold
  directory credentials. Photos served by the server.
- Personal contacts (OS address book, Google, Microsoft Graph) are read by the client with user consent
  and never uploaded (OS address book in stage 3, cloud accounts in stage 4).

### S-ADR-6. Presence and IM: Matrix, in stage 4

**Decision.** No chat or rich presence before stage 4. MWI (stage 1) and BLF (stage 3) are pure SIP
between client and PBX. In stage 4, chat, rooms, file transfer and presence come from a Matrix
homeserver chosen by the organisation. The Hail server is its OIDC provider, so signing in to Hail signs
in to Matrix; the core uses `matrix-rust-sdk` (Apache-2.0, compatible with MIT distribution); the
client publishes "on a call" as presence.

**Why.** Matrix is an open standard with several self-hostable servers (Synapse with Matrix
Authentication Service supports OIDC login; Conduit-family servers such as Tuwunel: OIDC login
unverified) and gives history sync, multi-device, E2EE and federation that a softphone would otherwise
reimplement. Telephony is the product's core; chat can wait.

**Rejected.** XMPP (smaller modern-client ecosystem, weaker multi-device story); SIP SIMPLE (uneven PBX
support, no history or multi-device sync); an own chat service.

## 8. Call history, CDR, quality, audit

- Call history: local in stage 1; stage 3 clients upload their own entries and get other devices'
  entries over the event channel. Stage 4: CDR ingest adapters (FreeSWITCH `mod_json_cdr` HTTP,
  Asterisk CDR/CEL) for calls no device saw.
- Quality: stage 3 clients post a summary per call; console shows per-user and per-PBX trends and flags
  calls with estimated MOS below 3.5. Optional RTCP-XR / RFC 6035 collector in stage 4.
- Audit: sign-ins (success and failure), token reuse, device enrol/revoke, every credential delivery,
  every admin change with before/after diff (secrets masked), dev mode at start, relay registration and
  relay outages. Export as JSON lines or syslog (stage 3).
- Recording itself is the PBX's job; client-side recording (stage 3) is controlled by the `recording`
  policy.

## 9. Admin console

React + TypeScript SPA embedded in the server. Signs in through the same OAuth server (browser flow,
client `hail-console`), keeps the session in an HttpOnly, Secure, SameSite=Strict cookie with a CSRF
token; strict CSP. Sign-in starts at `GET /console/sign-in` and returns through
`GET /console/callback`; the redirect URI `<issuer>/console/callback` is the only one allowed for
`hail-console`. Console sessions create no Device. Stage 1 role: `admin`. Stage 1 screens: users and
groups, SIP servers, SIP accounts and assignments, sign-in methods (password settings; list ready for
more), policies, devices, audit log; dev-mode banner. Stage 2: push and relay registration, relay
health, edge status, per-device push state with "test push". Stage 3: `helpdesk` and `auditor` roles,
method configuration for OIDC, LDAP, Kerberos with a "test sign-in" button, directory sources, quality,
account templates. Strings through OwnLate.

Delivery: the image builds `console/` and embeds `console/dist` in the binary (Cargo feature
`console-embed`; without it nothing is served). `/console/` serves the index with `no-cache` and an
`ETag`, hashed files under `/console/assets/` as immutable, and the index for any other path below
`/console/` without a file extension, except the sign-in routes, `session` and `api`. Paths are looked
up in the embedded bundle only; `%`, `\`, empty and dot segments answer 404. Console answers carry
`default-src 'self'` with no inline script or style, `frame-ancestors 'none'`, `nosniff`,
`Referrer-Policy: no-referrer` and a `Permissions-Policy` that grants nothing (DEPLOYMENT §3).

## 10. Deployment

- **Artefacts.** `hail-server` for Linux x86_64 and arm64 (glibc, because system GSSAPI is loaded at
  run time from stage 3), OCI images, a Podman compose file (server + Postgres), Quadlet units for
  systemd hosts; the `hail-edge` image and its Quadlet unit `hail-sip-edge` (stage 2; its compose
  profile `edge` exists only in the interop lab); Helm chart (stage 3).
- **Configuration.** One TOML file plus `HAIL_*` environment overrides; every secret also accepts a
  `*_file` path (Podman and Kubernetes secrets). Runtime settings (methods, policies, PBXs) live in the
  database and are edited in the console. Bootstrap: `hail-server admin init` (§4); dev mode only with
  `HAIL_DEV_MODE=1`.
- **First administrator.** Without `--password-file`, `admin init` prints the generated one-time password
  to stdout, so in a container, a Quadlet unit or a Kubernetes Job it lands in the container log and in
  whatever collects that log. Automation should mount a secret and pass `--password-file` with its path
  (mode 0400). The change forced at the first sign-in limits the damage of a logged password: once the
  administrator has signed in and chosen a new one, the logged password no longer works, but until then
  anyone who reads the log can use it first.
- **Third-party components page.** The deployment guide lists every upstream component shipped in a
  Hail image with its licence and source location. For `hail-edge` it states that Kamailio is
  GPL-2.0-or-later, runs as a separate unmodified process, is not linked with Hail code, and gives the
  pinned upstream version and source URL; the image carries the same data in OCI labels.
- **Upgrades.** Embedded migrations run at start under a Postgres advisory lock. Expand/contract
  discipline: release N's schema works with release N-1's binary, so rolling upgrades need no
  downtime. Downgrade = restore from backup.
- **High availability.** Server replicas are stateless behind any load balancer that passes
  WebSockets; events cross replicas via `LISTEN/NOTIFY`. PostgreSQL HA via the operator's choice
  (CloudNativePG, Patroni), documented, not shipped. Edge: one instance per organisation (amendment E-1
  to S-ADR-5); no HA for it in this design. A restart loses its in-memory contacts and dialogs, so phones
  are unreachable until they register again.
- **Backups.** Postgres dumps or WAL archiving. The key encryption key is backed up separately and
  never stored with the dumps; losing it makes stored SIP passwords and the relay key unrecoverable
  (re-register with the relay; devices re-send handles on next launch).
- **Observability.** Prometheus metrics, JSON logs, optional OpenTelemetry traces.
- **Image and probes.** Build the server image with `podman build --format docker`: the default OCI
  format drops `HEALTHCHECK`. The image runs as a non-root user without a shell; `hail-server
  healthcheck` is its health command. In Kubernetes use a `startupProbe` on `/healthz` with headroom for
  migrations, a `readinessProbe` on `/readyz` and a `livenessProbe` on `/healthz`. `/healthz` answers as
  soon as the listener is up, before the database is reachable; `/readyz` answers 503 while starting and
  while draining. While starting, sign-in, token and API paths answer 503 with `Retry-After: 5`.
- **Shutdown.** On SIGTERM the server reports not ready for `server.drain_secs` (default 5) so load
  balancers drop the replica, then stops accepting and waits for requests in flight up to
  `server.shutdown_timeout_secs` (default 30). A second signal exits immediately. A signal during
  start-up (bootstrap, the development seeding or the production guard) cancels the database query
  that step is waiting on, so the server exits at once even while another session holds a lock.
  `terminationGracePeriodSeconds` must be at least `drain_secs` + `shutdown_timeout_secs` plus margin.
- **Proxy in front of the console.** The admin API refuses every request that carries an
  `Authorization` header, even with a valid console cookie (ADMIN-API §1.2). A reverse proxy must not
  add one, so Basic auth or a similar proxy login cannot sit on the server's host.
- **Metrics port.** The image serves metrics on `:9090` (`HAIL_SERVER_METRICS_LISTEN`) and exposes only
  the API port. Do not publish the metrics port outside the monitoring network.
- **Database transport and secrets.** For a database outside the local host put `sslmode=verify-full`
  in the connection URL. Files named by `*_file` settings should be readable only by the service user
  (mode 0400); in Podman and Kubernetes mount them as secrets. A key file or an `admin` password file
  readable by group or others draws a warning naming the file and its mode.
- **Organisation.** `[organisation] name` (default "Hail") and `slug` (default derived from the name,
  else `default`; `HAIL_ORGANISATION_NAME`, `HAIL_ORGANISATION_SLUG`). The server creates the single
  organisation and the `local` password sign-in method on first start; later starts change nothing, and a
  method an administrator disabled stays disabled. A `local` method deleted by hand is created again at the
  next start.
- **Credential delivery limits.** `[credentials] per_minute` (default 30, 1 to 10 000,
  `HAIL_CREDENTIALS_PER_MINUTE`) caps deliveries per session; `per_user_per_minute` (default 120, 1 to
  100 000, `HAIL_CREDENTIALS_PER_USER_PER_MINUTE`) is one budget shared by all sessions and devices of a
  user; `audited_denials_per_minute` (default 10, 1 to 10 000,
  `HAIL_CREDENTIALS_AUDITED_DENIALS_PER_MINUTE`) caps how many refused requests per session are written
  to the audit log, the rest are only counted in `hail_credentials_unaudited_denials_total`. The windows
  are fixed one-minute windows kept in the memory of each replica: with N replicas a client spread over
  them gets up to N times each limit, and a restart starts the windows afresh. Each replica tracks at
  most 10 000 sessions, 10 000 users and 10 000 sessions with refused requests at a time. Ended windows
  are dropped first; while the table is still full, a request from a session or user that is not tracked
  yet gets 429 with `Retry-After` until the oldest window ends, and a refusal beyond the table is not
  audited. A tracked window is never dropped before it ends, so a crowded table never resets a user's
  count. `hail_credentials_delivered_total`, `hail_credentials_refused_total{reason}` and the unaudited
  counter are served with the other metrics.
- **Database extension.** The migrations create `pg_trgm` for the directory search. It is a trusted
  extension, so the role that runs the migrations needs only `CREATE` on the database (the owner has
  it); otherwise a superuser runs `create extension pg_trgm` in that database before the first start.
  The search uses GIN trigram indexes; GIN keeps recent inserts in a pending list that autovacuum
  merges, so a bulk import is searched fastest after `vacuum analyze`.
- **SIP server checks.** `[admin] sip_check_per_minute` (default 6, 1 to 60,
  `HAIL_ADMIN_SIP_CHECK_PER_MINUTE`) and `[admin] sip_check_allow_private` (default false,
  `HAIL_ADMIN_SIP_CHECK_ALLOW_PRIVATE`, `true` or `false`, also `1` or `0`). Warning: with
  `sip_check_allow_private` an administrator can make the server send SIP requests to loopback, the
  cloud metadata address and every private network the server reaches, which is server-side request
  forgery by design; set it only on a lab installation whose PBX lives on a private network, and the
  server logs a warning at start while it is on (§6.2).
- **Direct push.** `[push] mode` (`off` by default, or `direct`; `HAIL_PUSH_MODE`). In `direct` mode
  four more keys are required: `key_file` (`HAIL_PUSH_KEY_FILE`), the path of the APNs `.p8` key, read
  only from a file and never from an environment value, mode 0400; `key_id` and `team_id`
  (`HAIL_PUSH_KEY_ID`, `HAIL_PUSH_TEAM_ID`), the 10-character IDs from the Apple developer account; and
  `topic` (`HAIL_PUSH_TOPIC`), the app's bundle ID without `.voip`. `base_url` (`HAIL_PUSH_BASE_URL`)
  sends every push to another address instead of Apple's sandbox and production hosts; it exists for
  tests with the fake APNs (`hail-fake-apns` from the `hail-push` crate) and the server logs a warning
  at start while it is set. `serve` and `push test` refuse to start when the key file is missing or is
  not a PKCS#8 P-256 key; the error names the file, never its content. The server needs outbound HTTPS
  (HTTP/2) to `api.push.apple.com` and `api.sandbox.push.apple.com` on port 443.
- **Gravatar.** `[avatars] gravatar` (default false, `HAIL_AVATARS_GRAVATAR`, `true` or `false`, also
  `1` or `0`). On, the server fetches Gravatar pictures for users without an uploaded picture and
  shares their e-mail hashes and its own IP address with Gravatar (§7, Pictures); it then needs
  outbound HTTPS to `gravatar.com`, through the `http` or `https` proxy in `HTTPS_PROXY` when one is
  set, and a CA bundle, or `serve` stops at startup.
- **Audit retention.** `[audit] retention_days` (default 365, 30 to 3650, `HAIL_AUDIT_RETENTION_DAYS`).
  Every replica deletes older audit events once an hour. Stored idempotent admin responses live for
  24 hours; each idempotent creation deletes up to 100 expired ones before it stores its own. The
  database itself refuses to update audit events and to delete one younger than 30 days, whatever the
  setting.
- **Key encryption key.** Stored secrets (SIP passwords, signing keys) are encrypted under a key
  encryption key (KEK): exactly 32 random bytes, standard base64. Configure `[secrets] kek_file` (or `kek`,
  `HAIL_SECRETS_KEK_FILE`, `HAIL_SECRETS_KEK`; prefer the file, an environment value stays visible to the
  process environment) and, only while rotating, `previous_keks_files`. `hail-server keys generate --out
  <file>` writes a new key with mode 0600 and never prints it; `keys status` lists fingerprints and how many
  secrets each wraps; `keys check` verifies that every stored secret opens. The server refuses to start when
  a stored secret cannot be opened. Back the KEK up separately from database dumps: without it the stored
  passwords are lost.
- **KEK rotation.** Generate a new key; on every replica set `kek_file` to the new key and
  `previous_keks_files` to the old one and restart; run `hail-server keys rotate` once (it re-wraps data
  keys, never re-encrypts data, and can be repeated); when `keys status` shows only the new fingerprint,
  remove `previous_keks_files`.

## 11. Server security

- TLS by rustls or a reverse proxy; HSTS; the server refuses plain HTTP except `/healthz`.
- No default credentials in production mode; dev mode is opt-in, loopback-only unless a second flag is
  set, visible in console, discovery, logs, metrics and audit, and blocked from reaching production by
  the start-up guard (§4).
- Auth endpoints rate-limited per IP and per account; Argon2id; constant-time comparisons.
- Every query scoped by `org_id` through one repository layer that cannot be called without a scope
  (S-ADR-7); per-role authorisation matrix tests on every admin route.
- Outbound fetches configured by admins (OIDC issuers, CardDAV, LDAP, push relay URL) go through an
  SSRF guard that blocks loopback, link-local and metadata addresses unless explicitly allowed. The SIP
  server check has its own guard over every resolved address (§6.2).
- LDAP filter values escaped; OIDC `iss`, `aud`, `nonce`, `exp` and signature validated; JWKS cached
  with rotation.
- `cargo deny` (advisories, licences with the no-GPL-linking allow-list from DESIGN ADR-2),
  `cargo audit`, SBOM and Sigstore provenance on releases; fuzzing of JSON inputs to public endpoints.

## 12. API contract decisions

Fixed on 2026-12-02 for `hail-proto` (ROADMAP F2), before any client ships. Where earlier wording in
this file differed, this section wins.

### C-1. Encoding by path

- `/oauth/token`, `/oauth/challenge`, `/oauth/revoke`: `POST` with `application/x-www-form-urlencoded`
  bodies (RFC 6749 §4.1.3 and §6, draft-ietf-oauth-first-party-apps §4.1, RFC 7009).
  `/oauth/authorize`: browser `GET` with query parameters, and `POST` of its own sign-in page form.
  It answers with HTML pages and redirects, never JSON (§4 "Hosted sign-in page"). All other
  `/oauth/*` responses are `application/json`; errors are RFC 6749 §5.2 objects
  `{error, error_description?, error_uri?}`, plus `auth_session` where C-3 says so.
- `/api/v1/*`: JSON request and response bodies. Errors are RFC 9457 problem details
  (`application/problem+json`: `type`, `title`, `status`, `detail`, plus `code`, a stable snake_case
  string). Invalid or expired access tokens: 401 with `WWW-Authenticate: Bearer error="invalid_token"`
  (RFC 6750).
- `/.well-known/hail`: JSON.
- The OpenAPI document declares the media type per operation. In `hail-proto`, request types for
  `/oauth/*` are serialised with `serde_urlencoded`, never JSON; their fixtures are `.form` files.

### C-2. Clients, codes and PKCE

- Public client IDs, no secrets: `hail-desktop`, `hail-ios`, `hail-android`, `hail-cli`,
  `hail-console`.
- PKCE with `S256` is mandatory for every flow that ends in an authorization code, `challenge`
  included, from stage 1. The first `/oauth/challenge` request (no `auth_session`) carries
  `code_challenge` and `code_challenge_method=S256`; the server binds them to the new `auth_session`;
  later requests of the session may omit them, and a different value is `invalid_request`. A first
  request without `code_challenge` is `invalid_request`.
- `/oauth/challenge` never returns tokens. Its final answer is an `authorization_code`, which the client
  exchanges at `/oauth/token` with `grant_type=authorization_code`, `client_id`, `code`,
  `code_verifier`, and `redirect_uri` only for browser-flow codes.
- Authorization codes: single use, 60 s lifetime, bound to client ID, PKCE challenge, the requested
  `device_id` and, for browser flows, `redirect_uri`. A reused code revokes the tokens issued for it.
- DPoP (stage 3): discovery adds `dpop_signing_alg_values_supported`. When present, the client sends a
  DPoP proof header (RFC 9449) on the first `/oauth/challenge` request and on every `/oauth/token`
  request; the server binds `auth_session`, the code and the refresh family to the key thumbprint
  (header binding, not `dpop_jkt`), and returns `token_type=DPoP`. Stage 1 clients never send DPoP;
  stage 1 servers ignore the header. A server requires DPoP only for client versions that support it.

### C-3. Challenge request and response

Request parameters (form): `client_id`, `response_type=code`, `method` (discovery method ID, Hail
extension), `auth_session` (after the first response), `code_challenge`, `code_challenge_method`,
`device_id` (optional, C-5), then the current step's inputs as top-level parameters named by its
fields. These protocol names are reserved; field names match `^[a-z][a-z0-9_]{0,63}$` and must not be
reserved, which the server checks for every method at start-up.

Response: JSON with a mandatory `status` discriminator.

| `status` | HTTP | Members | Stage 1 client |
|---|---|---|---|
| `step` | 200 | `auth_session`, `step`, `fields`, `message`?, `error`? `{code, message}` | Renders the fields |
| `code` | 200 | `authorization_code` | Exchanges it at `/oauth/token` |
| anything else (reserved: `wait`, `redirect_to_web`) | 200 | Defined when introduced | Shows "this sign-in step needs a newer version of Hail", does not crash, returns to the method list |

In `hail-proto` this is an internally tagged enum on `status` with a catch-all unit variant
(`#[serde(other)]`). No untagged enums anywhere in the crate.

Errors:
- Correctable input (wrong password, wrong one-time code): `status: step`, same `step`, with
  `error.code` (`invalid_credentials`, `invalid_code`, extensible) and a localised `error.message`; the
  same answer for an unknown user and a wrong password; `auth_session` stays valid.
- Terminal: OAuth error object. `invalid_request` 400; `invalid_client` 401; `invalid_session` 400
  (unknown, expired or finished session: start again without `auth_session`); `access_denied` 403
  (account disabled, answered only after the correct password so that it does not reveal which names exist; a locked account or name looks like any wrong password, `invalid_credentials`); `temporarily_unavailable` 429 or
  503 with `Retry-After` (rate limit, maintenance). Unknown error codes: generic failure showing
  `error_description`.
- Control characters in `method` or `device_id` are `invalid_request`; in a `secret` field they are
  `invalid_request` and end the session; in a `text` field such as the user name they are an ordinary
  wrong answer.
- After 100 failures for a name within the window, sign-in by that name is blocked for networks
  (/24, /64) with no successful sign-in to the account in the last 90 days. The block lifts after 15
  minutes without failures, by a password reset by an admin, or by the admin unlock command. While it
  holds, the response is `invalid_credentials`. Limits and settings: §4 "Password sign-in".
- `auth_session`: opaque, server-generated, at least 256 random bits; expires 10 minutes after the last
  request and at the latest 30 minutes after the first; ends when a code is issued, on a terminal
  error, and after 5 failed inputs; bound to client ID, PKCE challenge and, from stage 3, the DPoP key.
  Handled as a secret (`Secret` type, redacted in logs); the client discards it on cancel.
- Labels and messages are localised by the server from `Accept-Language` (RFC 9110: weights, regions,
  `*`; the best supported locale wins, otherwise `en`; a header over 1024 bytes is ignored; `sr`, `pt`
  and `zh` select `sr-Latn`, `pt-BR` and `zh-CN` as described in `I18N.md`). The server ships `en` and
  eleven more languages: flat JSON catalogs in `crates/hail-server/locales/`, embedded at build time,
  one key per visible string with `{name}` placeholders; start-up fails when `en` lacks a key or a
  locale has an unknown one or uses other placeholders than `en`; a key a locale lacks shows the English
  text. Localised responses carry `Content-Language` and
  `Vary: Accept-Language` and stay `Cache-Control: no-store`. A locked name and a wrong password get
  the same text. OAuth `error_description` values are for developers and stay English.

### C-4. Challenge fields

Executor's proposal approved with these rules. `ChallengeField {name, kind, label, required, options}`:
`required` defaults to true; `kind` is `text`, `secret`, `otp` or `choice` (open enum; an unknown kind
takes the same "newer version" path as an unknown status); `options` (`{value, label}`) is required and
non-empty for `choice` and absent otherwise. `step` is a stable machine ID used by tests and logs, never
shown; `message` is optional display text.

### C-5. Devices

- A Device is one installation of a Hail app (client IDs `hail-desktop`, `hail-ios`, `hail-android`,
  `hail-cli`). Console sessions have no Device.
- The server creates or reuses the Device when `/oauth/token` exchanges an authorization code, and
  returns `device_id` in the token response (an RFC 6749 §5.1 extension member). Platform, app and core
  versions come from the `Hail-Client` header (C-6), which is required for the app client IDs on all
  `/oauth/*` and `/api/*` requests (`invalid_request` / 400 without it).
- Reuse: the client keeps `device_id` in the OS secret store and sends it as `device_id` in the first
  `/oauth/challenge` request or in the `/oauth/authorize` query. The server reuses the Device when it
  belongs to the signed-in user and is `active`, and revokes that Device's earlier sessions (one live
  session per Device). Otherwise (unknown, another user's, revoked) it creates a new Device. A revoked
  Device is never reactivated: revocation signs that installation out; blocking a person means
  disabling the user.
- Mutable data: `PUT /api/v1/me/device` with JSON `{model?, os_version?, push?}`, where `push` is
  `{handle, hpke_public_key, hpke_suite}` or `null` (unregister). Full replacement of these fields; sent
  after every sign-in and whenever a value changes. `GET /api/v1/me/device` returns the Device. Versions
  and `last_seen` are updated from the header on every request, not from the body.
- Handle format. A handle starting with `apns:` is a raw APNs token for direct mode (S-ADR-5,
  amendment): exactly `apns:<sandbox|production>:<64 lowercase hex characters>`, where the environment
  is the app's `aps-environment`. The server accepts it only when `push.mode` is `direct` and refuses
  any other `apns:` value with 400 `invalid_body`. Other handles are opaque relay handles: 1 to 4096
  characters without whitespace or control characters. A handle belongs to one app installation: when a
  Device stores a handle, every other Device holding the same handle (any user of the organisation) loses
  its push registration in the same transaction, so the last registration wins.
- Sessions belong to a Device; revoking the Device revokes its sessions; the next refresh gets
  `invalid_grant` and the client wipes provisioned secrets (DESIGN §3).
- Device representation approved: `{id, platform, app_version, core_version, model?, os_version?,
  status, last_seen, push_registered}`. `status` is `active` or `revoked` (open enum; clients treat an
  unknown value as revoked). `push_registered` is read-only: true when a handle is stored and the last
  relay delivery for it did not fail.

### C-6. `Hail-Client` header

An RFC 9651 Structured Field Dictionary, parsed with a structured-field library, never by hand:
`Hail-Client: app="hail-desktop", version="1.0.0", core="1.0.0", platform=macos, caps=(ice video)`.
`caps` is an inner list of tokens (space-separated, per RFC 9651); unknown keys and tokens are ignored.

### C-7. Time and value formats

- Timestamps: RFC 3339 strings in UTC with `Z`, at most millisecond precision when emitted; JSON Schema
  `format: date-time`. Clients accept any RFC 3339 offset and normalise to UTC. Durations are integer
  seconds or the unit named in the field (`expires_in`, `offline_grace_days`).
- Rust: the `time` crate with its RFC 3339 serde support. `chrono` is not used (RUSTSEC-2026-0543).
- `ca_pins` (renamed from `ca_pin`; a list so pins can rotate): each item is
  `sha256:<standard base64, padded, of SHA-256 over the DER SubjectPublicKeyInfo>`. A TLS chain is
  accepted when the host name matches and either the chain leads to a presented certificate whose key
  matches a pin or the leaf itself matches a pin (a pinned CA certificate that merely travels in the
  chain proves nothing, §6.2); with pins set, the OS trust store is not consulted. The MDM server pin
  (DESIGN §3) uses the same format.
- HPKE: suite `x25519-sha256-chacha20poly1305` (RFC 9180 KEM 0x0020, KDF 0x0001, AEAD 0x0003, base
  mode). `hpke_public_key` is the 32-byte raw public key in base64url without padding; `hpke_suite` names
  the suite and has only this value in stages 2 and 3.
- IDs are opaque strings; clients never parse them.
- Discovery `dev_mode`: Hail servers always emit it; a missing field means false (older or third-party
  servers).

### C-8. Credentials response

`{account_id, mode, auth_user, password, realm?, expires_at?}`. `auth_user` is required in every mode,
because edge and ephemeral user names differ from the AOR. `password` is the digest password in every
mode (PBX password, per-device edge password, HMAC-derived password). `expires_at` is required for
`ephemeral` and absent otherwise. In the profile, the account's `edge: bool` becomes an optional object
`edge {uri}`; `credential_mode = edge` exactly when `edge` is present, and such accounts always list
`edge` in `requires`, so a stage 1 client shows them as "needs update".
`edge.uri` is `sips:host[:port]`, `sips:host[:port];transport=tls` or `sip:host[:port];transport=tls`,
where `host` is a DNS name, an IPv4 address or a bracketed IPv6 address, with no user part and no other
parameter (no `;lr`); a client refuses any other form.

Delivery (`POST /api/v1/me/accounts/{id}/credentials`, stage 1 `static` only):

- Only app sessions with a device receive credentials; a console session gets 403 `console_forbidden`.
  The body is empty or `{}`; anything else is 400 `invalid_body`, a non-JSON media type 415
  `unsupported_media_type`, more than 1 KiB 413 `body_too_large`, a body not received within 10 s 408
  `body_timeout`.
- An unknown, foreign, malformed or unassigned account id gets the same 404 `account_not_found`.
  Assignment is read on every request, directly or through a group the user belongs to at that moment,
  so leaving a group stops delivery with the next request. `edge` or `ephemeral` accounts, accounts
  without a stored password and accounts the profile delivers as "needs update" get 409
  `credential_mode_unsupported`, `no_credentials` or `account_unusable`.
- 429 `rate_limited` carries `Retry-After` (§10, credential delivery limits). 503 `unavailable` with
  `Retry-After: 5` means the database, the secret store or the audit log did not answer within 5 s, or
  the server was already reading too many request bodies (64 per replica, shared with the OAuth forms
  and the device endpoint; a request without a body never needs one). 500
  is `internal`, as on the other `/api/v1/me` endpoints.
- A request counts against the session and user limits as soon as it is authenticated, before its body
  is read. A request refused because no body reader was free, because of its body (400, 413, 415, 408)
  or because the database did not answer still uses up that quota. This is deliberate: retries cannot
  probe for free. Each replica tracks at most 10 000 sessions and 10 000 users at a time; while the
  table is full, a session or user it does not track yet gets 429 with `Retry-After` until the oldest
  window ends. More than 10 000 users fetching credentials in the same minute on one replica, for
  example when every client reconnects after a PBX outage, therefore sees some 429s until windows end.
- Every delivery is written to the audit log as `credentials_delivered` before the response is sent;
  if that row cannot be written, the password is withheld with 503. The event means the server released
  the password, not that the client received it: the connection can still fail afterwards. A console
  session, an account id that is not a hyphenated UUID, and the 404 and 409 refusals are audited as
  `credentials_denied` with an internal `reason` in the details (`console_session`,
  `invalid_account_id`, `account_not_found`, `not_assigned`, `credential_mode_unsupported`,
  `no_credentials`, `account_unusable`), up to the audited denials limit (§10). The target is the
  account for the account refusals and empty (`null`) for `console_session` and `invalid_account_id`.
  Rate limits, body errors, 503 and 500 are not audited. The client sees only the public code, so
  `not_assigned` and `account_not_found` look the same to it.
- The token, session, device and user are checked when the request arrives; the lookup, the secret read
  and the audit row follow without checking the session again, normally within milliseconds and at most
  within the 5 s store timeouts. A session revoked
  inside that window can still receive the password once. This is accepted: a static password the device
  has already copied stays valid until it is changed at the PBX anyway (S-ADR-4).
- Known limitation: the server sets no `statement_timeout` or `lock_timeout`. When a lookup or an audit
  row gives up after 5 s, only the server stops waiting; the statement keeps running in Postgres until
  it finishes, for example until the lock it waits for is released.

### C-9. Events

- `GET /api/v1/events?last_event_id=<id>` upgraded to WebSocket, with `Authorization: Bearer`.
  Envelope `{id, type, time, data?}` approved; `id` is opaque and ordered per user; the server keeps
  events for 24 hours. An unknown or expired `last_event_id` makes the server send `resync` first, and
  the client refetches profile, directory and history. Unknown event types are ignored. `data` never
  carries secrets.
- Close codes: 4001 access token expired (refresh, reconnect with `last_event_id`); 4003 session
  revoked (sent after the `session_revoked` event when one was written; a revocation made outside the
  server closes with 4003 alone); 1001 server shutdown or no frame from the client for 70 s (reconnect
  with `last_event_id`); 1003 the client sent a data message; 1008 the client does not take frames in
  time (reconnect with `last_event_id`); 1009 a client frame over 4 KiB; 1011 the server cannot read
  events (reconnect with `last_event_id` after a delay).
- Refusals before the upgrade are `application/problem+json`: 400, 401, 403, 405, 426 (with
  `Upgrade: websocket`), 429 and 503 (with `Retry-After`), as in the OpenAPI document.

### C-10. Tolerant parsing of the profile and discovery

- Required in the profile: `schema_version`, `organisation.name`, `policy` (may be empty), `accounts`
  (may be empty). Required per account: `id`, `aor`, `credential_mode`, `sip_server.id`,
  `sip_server.domain`. Every other field is optional with a default: `label` = domain, `register` =
  true, `transport` = auto, `srtp` = optional, `rport` = true, `register_expires` = 3600, `keepalive` =
  30 s on TCP/TLS and 25 s on UDP, `dtmf` = rfc2833, `nat` = none, other booleans false, lists empty.
- `accounts` is parsed element by element. An element that fails to parse, lists a `requires` token the
  client does not support, or contains an unknown enum value is kept as "needs update" (with its `id`
  and label when readable) and never registered; the rest of the profile applies. Discovery
  `auth_methods` are parsed the same way.
- Unknown policy values fall back per key: `manual_accounts` → deny, `recording` → off, `auto_update` → ask; unknown codec
  names are dropped from lists, and an empty list means the client's defaults. The settings screen then
  shows "some settings need an app update".
- Server rule: any field or enum value added after schema version 1 that a client must understand to use
  an account correctly ships with a capability token in that account's `requires`. `schema_version`
  changes only for breaking changes; a client that does not know the version keeps its cached profile
  and shows "update required".
- The client caches the profile as received JSON and re-parses it on start with the same rules.

### C-11. Discovery endpoints

`endpoints` contains `authorize`, `token`, `challenge` and `revoke`. All are paths resolved against
`issuer` and must be same-origin with it; the client rejects a discovery document that violates this.
Sign-out sends the refresh token to `/oauth/revoke` (form, RFC 7009), which revokes the session.

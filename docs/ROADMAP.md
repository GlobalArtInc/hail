# Hail roadmap

See `DESIGN.md` and `SERVER.md` for the decisions this plan implements. Order decided by the owner on
2026-12-02: server first, macOS first, iOS second, then Windows, Linux, Android.

## 1. Stages

| Stage | Scope | Slices | Of them risky | Exit criterion |
|---|---|---|---|---|
| **1** | Complete server (discovery, password sign-in with the full method contract, profile, accounts, credential delivery, events, admin console, audit, bootstrap and dev mode, Podman deployment). macOS app: server address → sign-in → account → call, with hold, mute, DTMF, transfers, 2 lines, history, directory, MWI, URI links, diagnostics. Spike: baresip on iOS with CallKit | 45 | 20 | §4 acceptance on macOS; spike X1 verdict recorded |
| **2** | iOS app with CallKit and PushKit; edge; push relay; TURN; network-change handling; App Store publication | 21 | 14 | Wake-up ≥ 99 % over 1,000 scripted pushes; Wi-Fi ↔ LTE call survival on real iPhones; relay outage behaves as SERVER S-ADR-5 says; app approved in App Review |
| **3** | Windows and Linux desktop; Android; OIDC, Kerberos, LDAP, TOTP, device code, DPoP; ICE, DTLS-SRTP, video, conference, recording, BLF; synced history, quality, directories, HID, hotkeys, update policy, MDM, Helm, templates, ephemeral credentials, extra roles | 42 | 30 | Stage 1 acceptance repeated on Windows and Linux; stage 2 push criteria on Android |
| **4** | Former v2: Matrix chat and presence, native SAML, passkeys, multiple servers per client, Desktop API, CDR ingest, PBX adapters, ZRTP, UnifiedPush, white-label pipeline, RTCP-XR, cloud contacts, multi-organisation hosting, App Attest on the relay, Rust edge reassessment | not sliced | — | Decided at end of stage 3 |

Correction to the first version of this plan: its MVP had 43 slices (18 risky), not 41 as reported.

## 2. What moved

| Item | Before | Now | Reason |
|---|---|---|---|
| OIDC broker (old S7) | MVP | Stage 3, S17 | Owner: password only at start |
| S7 | OIDC broker | Browser-flow core with the server's hosted password page | Keeps the `browser` flow in clients from stage 1, so OIDC needs no client release |
| Bootstrap and dev mode | Part of S6/S14 | New slice S15 | Owner decision on `admin/admin` |
| Spike "baresip on iOS + CallKit" | — | Stage 1, X1 | iOS is second; this is the main technical risk |
| Keycloak in the lab (F3), OIDC part of T2 | MVP | Stage 3 | No OIDC in stage 1 |
| Windows and Linux parts of C2, C3, C9, D6, D8 | MVP | Stage 3: W1–W3, L1–L2 | macOS first; the core still builds on Linux for CI |
| Edge, push relay, `edge` credential mode | v1, with Android | Stage 2: E1–E5, R1–R3, S16 | iOS cannot receive calls while closed without them |
| TURN | v1 | Stage 2, M1 | iOS on cellular against PBXs without ICE |
| Network-change handling | v1 | Stage 2, I7 | iPhones switch networks constantly |
| ICE, Android, everything else of v1 | v1 | Stage 3 | Owner order |

Dependencies that changed: C6 and D2 now depend on S6 and S7 (hosted page) instead of Keycloak; T2
depends on S15; every iOS slice depends on the X1 verdict; I5 needs R1, E4 and E5; E2 needs S9 and S10.

## 3. Repository and rules for every brief

Monorepo `hail`, MIT throughout (DESIGN ADR-2): `crates/hail-proto`, `crates/hail-core`,
`crates/hail-cli`, `crates/hail-server`, `crates/hail-push-relay`, `apps/desktop` (Tauri 2 + React),
`apps/ios`, `apps/android`, `console`, `edge` (the fixed Kamailio configuration, its health check and Containerfile), `deploy`
(compose, Quadlet, Helm), `interop` (lab, SIPp scenarios), `third_party` (vendored baresip, libre,
BSD-3).

Rules each brief repeats:
- Everything in git in English; Conventional Commits; DCO sign-off; no comments in code.
- Containers with Podman (`podman compose`), never Docker-specific features.
- UI strings only through i18n keys; translations come from OwnLate.
- Checks the CI runs, and nothing less: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`, `cargo deny check` (licence allow-list: no GPL/LGPL/AGPL in anything linked); for
  TypeScript `pnpm lint`, `pnpm typecheck`, `pnpm test`, licence check.
- No secret in any log, error message, panic text or test snapshot.
- Tests proportional to the rule: one case per rule, no hundred-line fixtures.

Risk: **N** native/FFI, **C** concurrency/realtime, **S** security, **—** none. Risky slices go to
`coder-opus`; the rest to `coder-pro`, or `coder` where marked mechanical.

## 4. Stage 1 slices

### Foundation

| ID | Slice | Depends | Done when | Risk | Agent |
|---|---|---|---|---|---|
| F1 | Monorepo skeleton: cargo and pnpm workspaces, CI on Linux and macOS, licence gates, DCO check | — | CI green; a test branch adding a GPL crate fails `cargo deny` | — | coder-pro |
| F2 | `hail-proto`: discovery (full method list with `flow`, `dev_mode`), challenge steps and field kinds, profile, device and push fields, API DTOs, capability tokens; JSON Schema and OpenAPI export | F1 | Round-trip tests; unknown fields ignored; schema files diff-checked in CI | — | coder-pro |
| F3 | Interop lab: Podman compose with Asterisk (PJSIP, TLS), FreeSWITCH, Kamailio registrar, SIPp, baresip CLI; seeded users | F1 | One command brings it up; SIPp registers over TLS to all three PBXs | — | coder-pro |

### Server

| ID | Slice | Depends | Done when | Risk | Agent |
|---|---|---|---|---|---|
| S1 | Server skeleton: axum, TOML + env + `*_file` config, Postgres pool, migrations under advisory lock, `/healthz`, metrics, JSON logs, Containerfile | F1 | Two replicas starting together run migrations once; image builds with Podman | — | coder-pro |
| S2 | Schema and repository layer for all stage 1 entities, single implicit organisation (S-ADR-7) | S1, F2 | A query without an organisation scope does not compile; scope comes from the single-organisation context | S | coder-opus |
| S3 | Secret store: AES-256-GCM envelope encryption, KEK from file/env, `keys rotate` | S2 | Wrong or missing KEK fails closed at start; rotate re-wraps all rows; no plaintext in logs | S | coder-opus |
| S4 | Discovery endpoint and method plug-in trait; methods from `AuthMethod` rows | S2, F2 | `/.well-known/hail` matches the schema; disabled methods absent; cache headers set | — | coder-pro |
| S5 | Token service: `/oauth/token` (code, refresh), EdDSA keys with `kid` rotation, refresh rotation and reuse detection, devices, sessions, revoke, auth middleware | S3, S4 | Reused refresh token revokes the family and is audited; revoked session gets 401 on profile within one request | S, C | coder-opus (xhigh) |
| S6 | Password method through the plug-in trait on `/oauth/challenge`: Argon2id, per-IP and per-account limits, lockout, forced password change step | S5 | Brute-force test hits the limit; `must_change_password` user gets the change step before any token | S | coder-opus |
| S6-i18n | Password sign-in prompts (field labels, step messages, error messages) and the hosted sign-in page through i18n keys chosen by `Accept-Language` (SERVER §12 C-3); stage 1 ships `en` and `ru` | S6 | Two locales answer with their own texts; no user-visible literal left in the password method | — | coder-pro |
| S7 | Browser-flow core: `/oauth/authorize`, redirect validation (loopback any port for the desktop client, registered scheme for iOS, exact match otherwise), server-hosted password page. A `hail-console` code exchanged at `/oauth/token` gives a bearer token that `/api/v1/me/*` accepts as the same user and the admin API refuses with `401`; its refresh family follows `tokens.refresh_ttl_secs`, not the console settings (ADMIN-API §1.2) | S6 | Console and a test client sign in through the browser; foreign redirect URI rejected | S | coder-opus |
| S7-open | Open after S7: the iOS callback scheme `dev.globalart.hail` is a constant taken from the desktop bundle ID and becomes a setting matching the real iOS bundle ID; `form-action 'self' http:` for the `[::1]` loopback redirect (SERVER §4 "Hosted sign-in page") is checked by hand in Chrome and Safari | S7 | Scheme setting done before I3; both browsers submit the page to `[::1]` before C6 | — | coder-pro |
| S8 | Profile endpoint with ETag; policy merge org < group < user with locked keys; `manual_accounts`; `requires` | S2, S5 | Table-driven merge tests; 304 on unchanged ETag | — | coder-pro |
| S9 | Credential delivery: assignment check, live session check, decrypt, audit | S3, S8 | Unassigned account → 404; revoked device → 401; each delivery audited; secret absent from logs | S | coder-opus |
| S10 | Event WebSocket: auth, `LISTEN/NOTIFY` fan-out across replicas, resume by last id, bounded queues | S5 | A change on one replica reaches a client on another; a slow client is dropped, not buffered without limit | C | coder-opus |
| S11a | Admin authorisation guard (`admin` role); console session cookie (HttpOnly, SameSite=Strict) with CSRF token | S5 | Role matrix test over every admin route; POST without CSRF token rejected | S | coder-opus |
| S11b | Admin CRUD: users, groups, SIP servers (all stage 1 fields of SERVER 6.1), accounts, assignments, methods, policies, devices (revoke), audit query; secrets write-only. Carried over from S11a: problem members `request_id`, `errors`, `sign_in_url`, `retry_after_seconds` and `detail` in `hail-proto` and OpenAPI (ADMIN-API decision 4); `429` limits for sign-in and `reset-password` (decision 19); `[console]` configuration of the cookie name and session lifetime through `ConsoleSettings::new` (ADMIN-API §1.2) | S11a, S3 | OpenAPI covers all routes; no response contains a stored secret | — | coder-pro |
| S12 | Internal directory search (users + extensions, trigram index) | S2 | Prefix and fuzzy search tests | — | coder |
| S13a | Console shell: sign-in, layout, i18n, dev-mode banner, users and groups | S11b | Works against a seeded server; all strings are keys | — | coder-pro |
| S13b | Console screens: SIP servers, accounts and assignments, methods, policies, devices, audit. The screens landed in main before S13a closed, built against the mock API; this slice now checks them end to end against a seeded server | S13a | Each screen creates, edits and deletes its entity end to end | — | coder-pro |
| S13-open | Open after S13a: the server does not route `GET /overview` (ADMIN-API §2.2) or `PUT /users/{id}/account-order` (§2.3), which the console already calls; until they exist the start page says the overview is not available yet and moving a user's accounts fails with `not_found`. Stale-version reload (ADMIN-API §1.7) is offered on user, group, policy, SIP server and method edits; the SIP account side panel still shows only the text | S11b | Both routes served by the server and used from the console against a seeded server | — | coder-pro |
| S13-embed | Console delivery: `console/dist` embedded in `hail-server` behind the `console-embed` feature and served under `/console/` with the index fallback, a strict CSP and cache headers; the server image builds the console | S13a, S14 | Image smoke: `/console/` answers the index, its script and stylesheet with their types; the console sign-in routes keep precedence; no path leaves the bundle | S | coder-opus |
| NOTICES | Third-party licence texts: `THIRD_PARTY_LICENSES_SERVER.md` (Rust crates of the server image and the console's npm packages) and `THIRD_PARTY_LICENSES_DESKTOP.md` generated by `scripts/gen-third-party-licenses.py`; the image carries the server file in `/usr/share/doc/hail/` and serves it at `/console/licenses.txt`; CI regenerates and compares | S13-embed, S14 | Image smoke fetches `/console/licenses.txt`; CI fails when `Cargo.lock` or `pnpm-lock.yaml` changed and a file did not; the image does not build without the file | — | coder-pro |
| S14 | Deployment: compose (server + Postgres), Quadlet units, deployment guide with the third-party components page; CI smoke test | S15 | CI: compose up, `admin init --email <name@domain.tld> --password-file`, discovery 200, password sign-in through `hail-cli` | — | coder-pro |
| S15 | Bootstrap and dev mode (SERVER §4): `admin init`, random one-time password, `HAIL_DEV_MODE`, loopback guard, `HAIL_DEV_MODE_ALLOW_REMOTE`, audit event, discovery flag, production start-up guard | S6 | Tests: no account exists without `init` or dev mode; second `init` refuses; dev mode seeds `admin/admin` only on an empty database; non-loopback bind fails without the second flag; `dev_mode_enabled` audited at each start; discovery shows `dev_mode: true`; restart without dev mode refuses while `admin/admin` still verifies | S | coder-opus |
| S17 | SIP server reachability check (asked for by the owner 2026-12-07): `POST /api/v1/admin/sip-servers/{id}/check` and a "Check connection" button on the SIP server form. The server resolves the domain (DNS SRV and NAPTR, A and AAAA), sends a SIP OPTIONS request over each transport the server allows (UDP, TCP, TLS with the certificate verdict) and returns one result per target: addresses, port, transport, TLS verdict, response code, round trip. Guarded against server-side request forgery (no loopback, link-local or private targets unless `[admin] sip_check_allow_private` is set), rate limited per administrator, audited without secrets. Later part: per-account registration state reported by the apps. Status: the server part is in main (S17-check: `hail-sipcheck`, both check routes, limits, guard and audit; the form check route is `POST /api/v1/admin/sip-servers/check`); the console button and result view come in the next slice | S11b, S13a | Against the lab PBX a reachable server, a wrong port, a TLS name mismatch and a DNS failure each give a distinct result; the guard refuses a loopback target; the console shows the per-target result | S | coder-opus (server), coder-pro (console) |

### Client core (built for macOS, and Linux for headless CI)

| ID | Slice | Depends | Done when | Risk | Agent |
|---|---|---|---|---|---|
| C1 | Core skeleton: runtime ownership, event bus to UIs, SQLite store and migrations, settings | F2 | Event bus delivers in order; store migrates from empty | — | coder-pro |
| C2 | Secret store over the macOS data protection keychain and the Linux Secret Service behind `auth::SecretStore`; `open_secret_store` with `Auto`, `LoginKeychain` and `Memory` reports its backend; `Auto` without a store keeps secrets in memory (`Ephemeral`) and never writes a file (ADR-6) | C1 | Data protection keychain in the signed build (checked in D8); explicit `LoginKeychain` in unsigned builds; `Auto` never writes to a file keychain; headless Linux without the service → `Ephemeral` with the reason | S, N | coder-opus |
| C3 | baresip + libre vendored build for macOS (arm64, x86_64) and Linux with the stage 1 module set; licence notices | F1 | Static library builds in CI; module list asserted at start; notices generated | N | coder-opus |
| C4 | SIP engine wrapper: dedicated libre thread, command queue, bounded event channel; accounts, register, call, answer, hang up, hold, DTMF (3 modes), REFER blind and attended | C3, F3 | Against lab Asterisk with file audio: every operation; clean shutdown with live calls; no baresip pointer leaves the thread | N, C | coder-opus (xhigh) |
| C5 | Call model reducer: lines, call waiting, hold rules, transfer orchestration, DND | C4 | Recorded event sequences replayed; no I/O in the module | — | coder-pro |
| C6 | Auth client with generic flows: discovery resolution (URL, host, e-mail), `challenge` step loop with server-described fields, `browser` flow with loopback + PKCE, unknown flows greyed out, single-flight refresh, sign-out | C2, F2, S7 | Password via challenge and via hosted page; a fake server offering an extra step with a known field kind works without code change; unknown field kind stops cleanly; 20 concurrent calls on an expired token cause one refresh | S, C | coder-opus |
| C6-open | Open after C6: `api` and `min_client_version` from discovery are not checked before the first API call (the sign-in client only exposes `Server::document()`; C7 did not add the check and moved it to C7-open); `Accept-Language` (SERVER §12 C-3) is not sent yet; system proxies are not used; on desktop the trust store is read by `rustls-native-certs` without revocation, iOS uses the platform verifier (DESIGN §3); whether the loopback listener keeps listening after a wrong request, and whether the server tolerates a repeated refresh whose answer was lost (today it is reuse and ends the session), wait for the architect | C6 | Each item decided or turned into a slice | — | coder-pro |
| C7 | Provisioning sync: profile with ETag, diff to engine accounts, credentials into keychain, wipe on revoke, WebSocket listener with backoff, offline grace | C4, C6 | Admin revoke → accounts unregistered and secrets gone within 5 s; server stopped → registrations continue | S | coder-opus |
| C7-open | Open after C7 (`docs/design/PROVISIONING.md`): the `AccountEngine` adapter over `hail_sip::SipEngine` and the mapping of profile values the engine does not model (transport `auto`, DTMF `inband`, `register: false`, `ca_pins`); the discovery `api` and `min_client_version` check from C6-open; starting while the server is down, which `AuthClient::restore` cannot do without discovery; picking up a password changed on the server without a change of its account in the profile; whether expired offline grace should also delete the stored passwords; binding the profile cache and stored passwords to the signed-in user, and refusing a second running `Provisioning` for one issuer; passwords an incomplete wipe left behind are removed only by the next session's wipe for the same issuer (no purge at start); the final `Revoked` is published before the old session signs out, so an immediate new sign-in can lose its refresh token (publish after sign-out, or delete only the own token); whether a line on credentials of its earlier account needs its own line state instead of `Active` plus a problem; the server test of revocation over the event stream once S10 serves `/api/v1/events` (today it relies on the 1 s fallback poll) | C7 | Each item decided or turned into a slice | — | coder-pro |
| C8 | Manual accounts and `manual_accounts` policy gating | C7 | Deny hides and disables manual accounts while signed in and restores them after sign-out | — | coder-pro |
| C9 | macOS audio devices: enumeration, hot-plug, separate capture/playback/ring devices, switch mid-call | C4 | Unplugging the active device mid-call moves audio to the default device without dropping the call (manual check, recorded in the PR) | N | coder-opus |
| C10 | Local call history; directory search client | C5, C7 | Answered, missed, outgoing entries; search hits lab server | — | coder-pro |
| C11 | Diagnostics: tracing with redaction, SIP trace toggle with 24 h expiry, live call stats, export bundle | C4 | Redaction test with Authorization headers, `a=crypto`, tokens; bundle contains none | S | coder-opus |
| C12 | `hail-cli run` over `Client::execute` (BRIDGE.md section 9): JSON lines on stdin and stdout, exit codes, `discover` and `version`; `--secret-store auto\|login-keychain\|memory` (or `HAIL_SECRET_STORE`) and the secret store backend in the JSON | C14, C15, C16 | Scriptable call between two `hail-cli` instances through lab Asterisk; the JSON names the backend, `Ephemeral` with its reason | — | coder-pro |
| C14 | `hail-client` crate (ADR-7, BRIDGE.md): `Client::start`, secret store, engine adapters (`AccountEngine`, `AudioRouteSink`), one actor, `WireState`, stream with `rev` and resync, `Request` dispatch skeleton, wire fixtures | C2, C4, C7, C8, C9 | The actor starts the core and the engine, publishes the first snapshot and restores a stored session; fixtures pin the wire format | C, S | coder-opus |
| C15 | Sign-in orchestration in the actor: discover, methods, challenge, browser, back, cancel, restart, skip, sign-out, revoked, provisioning start and `follow` | C14, C6 | Both sign-in flows end in provisioned lines on the lab server; the password is in no snapshot, log or error | S, C | coder-opus |
| C16 | Call executor: call model driver, engine replies, `EventsSkipped` reconcile, DND, transfers, history record on `CallEnded` (drops the record of an issuer whose session has ended), mute flag | C14, C5, C10, C17 | Every call operation runs through `Client::execute` against a fake engine; a record of an ended session is dropped | C | coder-opus |
| C17 | `hail-sip`: per-call mute on the engine thread | C4 | The outgoing audio is silent while muted; engine-thread test | N, C | coder-opus |
| C16-merge | Open after wave 5c (2026-12-07): branch `c16-calls` (accepted with two open findings) is not in main. It conflicts with D2, D4, D5 and D7 bridge parts in nine files (`actor/dispatch.rs`, `actor/mod.rs`, `actor/signin_tests.rs`, `wire/mod.rs`, `wire/state.rs`, `tests/support/mod.rs`, `tests/support/sample.rs`, `tests/wire.rs`, `src-tauri/src/acl_tests.rs`). Merge it onto main first, then close its findings: a call that ends while the server revokes the session can leave a history record behind the wipe (decide: write only while the issuer is active, and purge once more after the wipe); the post-parse allowlist `user_safe` in `call_target.rs` has no test and one mutant lets `#` through | C14, C15, C17, D4, D5, D7 bridge parts | All `call_*` requests run through `Client::execute`; the history guard and the allowlist have tests that fail without them | S, C | coder-opus |
| D7-open | Open after D7-bridge, partly closed by TAILS: the window-label check of `diagnostics_export` is tested in `commands/tests.rs`, and the screen shows the app and core versions of the shell snapshot (About data). Still open: the snapshot has no build and the core reports no registrations yet, so those rows stay empty until the architect decides where they come from | D7-bridge | The diagnostics part of the snapshot carries what the screen shows | S | coder-opus |

### macOS app

| ID | Slice | Depends | Done when | Risk | Agent |
|---|---|---|---|---|---|
| D1 | Tauri shell: bridge to core, menu bar item, single instance, main and incoming-call windows, i18n scaffold | C1 | Second launch focuses the first | — | coder-pro |
| D2 | First run and sign-in screens: address/e-mail, method picker, generic challenge form, browser waiting, dev-server banner, secret store banner for `Ephemeral` and `LoginKeychain`, errors | D9, C15 | Both flows work against the lab server; server domain visible on every sign-in screen; an unsigned `tauri dev` build shows the `Ephemeral` banner and asks to sign in after a restart | S | coder-opus (bridge), coder-pro (screens) |
| D3 | Dialer, active call with line cards, hold, mute, keypad, transfer flow, incoming-call window | D9, C16 | All stage 1 call operations from the UI against lab Asterisk | S, C | coder-opus (bridge), coder-pro (screens) |
| D4 | Settings: accounts (provisioned locked, manual editable), audio devices with level meter and test tone, about | D1, C8, C9 | Device changes apply mid-call | — | coder-pro |
| D5 | History, directory, favourites, MWI badge | D1, C10 | Call back from history works | — | coder |
| D6 | URI handlers `tel:`, `sip:`, `sips:`, `callto:` on macOS; strict parser in core; pre-fill, never auto-dial | D3 | Fuzzed parser; malformed URIs rejected; a link in a browser pre-fills the dialer | S | coder-opus |
| D7 | Diagnostics screen and export: export through the save dialog (BRIDGE.md section 8), nullable call stats; the trace switch with confirmation moves to stage 3 with C18 | C11, D9 | The screen shows what the engine reports and "not reported" for the rest; export refuses an existing name without overwriting; live call stats and the SIP message tap move to stage 3 | S | coder-opus (bridge), coder-pro (screen) |
| D8 | macOS packaging: notarised DMG and PKG, signed updater manifest, release workflow; keychain: `keychain-access-groups` entitlement, Developer ID provisioning profile embedded in the app, `kSecAttrAccessGroup` in every keychain query (ADR-6) | D1 | Clean-machine install without Gatekeeper warnings; keys only in CI secrets; the release build opens the data protection keychain and sign-in survives a restart | S | coder-opus |
| D9 | Desktop bridge base (BRIDGE.md): `Client` in Tauri state, `core_*` commands on it, `state_subscribe` channel, error codes, window capabilities and ACL tests; TS `contract.ts` parsers and `TauriBackend` state mapping | D1, C14 | A command added to a window without being listed fails the rights test; a snapshot reaches the TS state | S | coder-opus |
| D9-open | Open after D9 (BRIDGE.md sections 2 and 5): `call_answer` and `call_decline` from the incoming window check the ringing list mirrored by the bridge, so a call that left phase `incoming` between that check and the actor still runs the command; the phase check moves into the actor (a flag in the `Request`) with C16 and D3, the bridge check stays as a fast filter. Whether the UI may treat the state as updated when a command's promise resolves (channel messages of 8192 bytes or more arrive through a separate fetch) or a command returns its `rev`: decide before D2 | D9 | Each item decided or turned into a slice | S, C | coder-opus |
| D3-open | Open after D3-bridge, partly closed by D3-screens (BRIDGE.md, D3-screens notes): the `Call` type now carries the pending hold, `remoteHold`, `ending`, the transfer kind and stage, the transfer request and the line, and the transfer request has its two actions; `not_found` from `call_answer`, `call_decline` and `call_hangup` is shown (decided: it is not silent); `Call.quality` stays hidden without a reported MOS. Still open: `answering`, `calling` and `early_media` all show as ringing apart from the incoming direction; the D9-open phase check (the reducer in the actor refuses a stale `call_decline` and `call_answer`, but no flag in the `Request` was added; decide whether D9-open is closed); stream notices (`transfer_failed`, `call_ended`) are not handled, so a failed blind transfer only loses its progress line; the main window shows no call-waiting card with the Tauri backend; the repeated-click guard releases on a state change or after 3 s because actions return nothing (a result per action would replace the time limit); `TauriBackend.ts` is at the 400-line limit, so the incoming-window part moves to its own file with the next change there; real calls against lab Asterisk, the incoming panel above other applications and the narrow and wide layouts are manual checks | D3 | Each item decided or turned into a slice | S, C | coder-opus (bridge), coder-pro (screens) |
| D2-open | Open after D2-screens (BRIDGE.md, D2-screens notes): the sign-in wire carries no `devMode` of the discovered server, so the development banner shows only once the session has a server; the wire has no user name or e-mail, so the signed-in line names only the server and the sidebar shows no person; the tray has no `registering` state or icon, and no TS caller sets the tray state yet; the texts `app.status.update`, `app.update.required.*` and `app.settings.accounts.denied.body` still name Example Corp; no command reopens the browser of a running wait, so the screen offers cancel and the method list offers the retry; real runs against the lab server and an unsigned `tauri dev` build are manual | D2 | Each item decided or turned into a slice | S | coder-pro |
| D5-open | Open after D5-screens (history and directory on the core queries, BRIDGE.md notes): favourites and the voicemail badge are not in stage 1 but the Favourites and Voicemail entries still show in the sidebar and tabs (hide them or keep the empty states); the directory minimum of 2 characters and "call back" on the account of the entry are screen choices to confirm (since D3-bridge it never falls back to another account: an entry whose account is gone or not registered shows `account-unavailable`); the history `Missed` filter works on the loaded pages only; manual checks with a running core: history after real calls, directory against the lab server, rate limit | D5-screens | Each item decided or turned into a slice | — | coder-pro |
| D5-open | Open after D5-screens, partly closed by TAILS: call back goes through the account of the entry and says the account is not registered when it is not, with no fallback to another one; Favourites and Voicemail show only in the mock backend. Still open: the directory minimum of 2 characters is a screen choice to confirm; the history `Missed` filter works on the loaded pages only; manual checks with a running core: history after real calls, directory against the lab server, rate limit | D5-screens | Each item decided or turned into a slice | — | coder-pro |

### Tests and spike

| ID | Slice | Depends | Done when | Risk | Agent |
|---|---|---|---|---|---|
| T1 | Interop suite: `hail-cli` against Asterisk, FreeSWITCH, Kamailio + baresip far end: TLS register, calls both ways, hold, DTMF ×3, blind and attended transfer, SDES-SRTP | C12, F3 | Runs in Linux CI, report per PBX × scenario. Done: `scripts/interop-tests.sh` and `.github/workflows/interop.yml` (3 PBXs × 10 scenarios, `crates/hail-cli/tests/interop`; table in the job summary, `report.json` as an artifact; see `interop/README.md`). Run locally on Apple silicon (arm64 Linux containers, FreeSWITCH and Kamailio under emulation); the workflow has not run in GitHub yet | — | coder-pro |
| T1-open | Open after T1: (1) skipped on all PBXs: DTMF over SIP INFO and in-band, because `manual_create` has no DTMF field (SIP INFO is reachable only through a provisioned account; T2 supplies that account but covers no DTMF, so it is still open) and the engine has no in-band DTMF; (2) skipped on FreeSWITCH: hold, because by default FreeSWITCH does not forward a hold re-INVITE to the far end of a bridged call, and with `proxy-hold=true` in the profile the attended transfer breaks (the far end stays held); a second profile with `proxy-hold` on its own port would give both; (3) skipped on Kamailio: attended transfer, because hail-cli as the target of an INVITE with `Replaces` drops the replaced call and answers the new one 486; needs a product decision; (4) the SRTP scenario cannot assert that the call state says the call is encrypted: `WireState` has no encryption field and `diagnostics.stats` is empty until C18; (5) hail-cli with `srtp: optional` offers `a=crypto` in `RTP/AVP` and FreeSWITCH rejects that with 488, and `srtp: required` cannot take a call from Asterisk with optimistic SDES (it offers `RTP/AVP`); (6) DTMF from the far end to hail-cli is not asserted: hail-cli shows no received digits; (7) CI run on GitHub and the compose provider there (`podman-compose`) are not observed yet | T1 | Each item decided or turned into a slice | — | coder-pro |
| T2 | Vertical slice E2E: server in production mode + Asterisk; seed through admin API; `hail-cli` signs in with password (challenge form), receives account, calls SIPp, device revoked | S14, S15, C12, T1 | One CI job covers the full chain. Done: `scripts/e2e-tests.sh` and `.github/workflows/e2e.yml` (deploy compose in production mode on `http://127.0.0.1:8080`, lab Asterisk with TLS, SIPp peer 1006; `crates/hail-cli/tests/e2e`, steps in `interop/README.md`). Out: the browser flow, because the server refuses it for the `hail-cli` client and `hail-cli` cannot run it (it belongs to the desktop app, D-slices); media (the SIPp peer sends no RTP); a persistent secret store (`hail-cli` has none on Linux, so "the cached password is gone" is asserted on the state and the data directory only); the old-token check runs on a second device signed in over raw HTTP, because `hail-cli` exposes no tokens. Run locally on Apple silicon with both compose providers (all 11 steps passed); the workflow has not run in GitHub yet | — | coder-pro |
| T3 | (deferred out of stage 1, 2026-12-06) Audio quality: reference WAV through a call between two `hail-cli`, ViSQOL scores for Opus, G.722, G.711, clean and with netem loss/jitter | T1 | Job fails below the baseline minus tolerance | — | coder-pro |
| T4 | (deferred out of stage 1, 2026-12-06) Fuzzing: `cargo fuzz` for `hail-proto` and the URI parser; libFuzzer harness for libre SIP and SDP decoders; nightly | C3, D6 | Nightly job; crashes filed automatically | N | coder-opus |
| X1 | Spike: libre + baresip as an iOS xcframework, minimal Swift app, CallKit outgoing and locally triggered incoming call, `audiounit` started only after CallKit activates the audio session, call to lab Asterisk on a real iPhone, lock screen, hold, interruption by a cellular call | C3 | Written verdict (go / no-go) with measured time from "call reported" to "registered and ringing" (target ≤ 3 s), two-way audio confirmed, problems listed; a no-go goes to the architect before stage 2 starts | N, C | coder-opus |

### Order and acceptance

Lanes after F1: **server** S1→S2→S3→S4→S5→S6→{S7, S15, S8, S10, S11a}→S9→S11b→S13a→S13b, S14 after S15, S13-embed after S13a and S14;
**engine** C3→C4→{C5, C9, C11} and X1 after C3; **client** C1→C2→C6 (needs S7)→C7→C8→C10→C12;
**macOS** D1 after C1, then D2–D8. Critical path: F1→S1→S2→S3→S5→S6→S7→C6→C7→C12→T2.

Stage 1 acceptance, on a clean Mac: install the notarised package; enter the server address; sign in
with password (challenge flow); sign out and sign in again through the browser flow; the provisioned
account registers over TLS to Asterisk and to FreeSWITCH; calls both ways with SDES-SRTP, Opus, then
G.711; hold, mute, DTMF ×3, blind and attended transfer, second incoming call during a call; admin
revokes the device: within 5 s the account unregisters and its password is gone from the Keychain,
manual accounts keep working; server stopped: calls continue with the cached profile; full manual
walk-through of every screen at narrow and wide window sizes, findings listed for the owner.

## 5. Stage 2 slices (iOS)

All iOS slices start only after a "go" from X1.

| ID | Slice | Depends | Done when | Risk | Agent |
|---|---|---|---|---|---|
| I1 | UniFFI Swift bindings and xcframework build of the core for device and simulator | X1, C7 | Swift test calls sign-in and receives events | N | coder-opus |
| I2 | iOS shell: SwiftUI app, onboarding, method picker, generic challenge form | I1 | Password sign-in against the lab server | — | coder-pro |
| I3 | iOS Keychain store and `ASWebAuthenticationSession` browser flow | I1, S7 | Browser flow works; secrets only in Keychain with `ThisDeviceOnly` access | S | coder-opus |
| I4 | CallKit integration: incoming/outgoing, audio-session handover to the engine, hold and mute actions, several calls | I1 | Every stage 1 call operation through CallKit on a real iPhone | N, C | coder-opus (xhigh) |
| I5 | PushKit: token, relay handle, HPKE decryption, CallKit report inside the push callback, connect to edge | I4, R1, E4, E5 | App killed and phone locked: a call rings within 3 s on 99 % of 1,000 scripted pushes | S, C, N | coder-opus (xhigh) |
| I6 | iOS screens: dialer, history, directory, settings, diagnostics, device health | I2 | All screens against the lab | — | coder-pro |
| I7 | Network-change handling in the core (macOS and iOS): path monitor, new flow, re-REGISTER, re-INVITE | C4 | Wi-Fi ↔ LTE switch mid-call on a real iPhone: audio back within 2 s | C | coder-opus |
| I8 | iOS audio routes: receiver, speaker, Bluetooth, wired; route changes mid-call | I4 | Route changes keep the call | N | coder-opus |
| M1 | TURN with server-issued REST credentials; coturn in the lab and compose profile | S9, C7 | Call from an iPhone on LTE to a PBX without ICE and with `rtp_symmetric=no` has two-way audio | S | coder-opus |
| E1 | Edge image and fixed config: pinned upstream Kamailio, Containerfile with licence and source labels, one shipped `kamailio.cfg` (no generated config) with TLS devices, digest from the `edge.subscriber` view, upstream registration from `edge.uacreg`, forking, RPC behind a bearer token, `/metrics`, per-source and per-account abuse limits; single instance | F3 | Image builds; `scripts/edge-tests.sh` passes in CI against Asterisk | S | coder-opus |
| E2 | Server edge control: the server writes `edge.edge_line` and `edge.edge_upstream` (HA1 of the PBX credentials, never the password) read by the edge through views under a separate DB role, per-device edge credentials through the existing device endpoint, `edge` credential mode in the profile, RPC calls and status polling with the bearer token | E1, S9, S10 | Device revoked, user disabled or account unassigned → edge rejects the line's next REGISTER; PBX password never in the profile or the edge tables | S | coder-opus |
| E3 | Upstream registration on behalf and forking to all devices of an account, end to end from the console | E2 | With the PBX allowing one contact per extension, Asterisk and FreeSWITCH hold only the edge's contact and refuse a direct registration; INVITE rings every registered device | C | coder-opus |
| E4 | Wake-up: `tsilo` suspension, HTTP call to the server, branch append on registration, hold timeout, CANCEL during wake, immediate 480 when no push is possible | E3 | SIPp scenarios for each case pass | C | coder-opus (xhigh) |
| E5 | Server wake API, device HPKE keys and push handles, payload encryption, push dispatch through the relay client | E2, R1 | Payload decrypts only with the device key; wrong `server_id` refused by the relay | S | coder-opus |
| R1 | Push relay: server registration with Ed25519 keys and signed requests, sealed handles, quotas, APNs VoIP and standard senders, FCM sender, invalid-token handling | F2 | Replay outside 60 s rejected; handle from another server rejected; quotas enforced; no handle or payload persisted | S | coder-opus (xhigh) |
| R2 | Relay operations for the owner: Quadlet deployment, monitoring, admin CLI (block server, quotas), retention jobs, 24 h access-log rotation | R1 | Runbook tested on a fresh VM | — | coder-pro |
| R3 | Server relay client: opt-in registration, key storage under KEK, health probe, outage banner, audit, metric, `push.mode = direct` | R1, S3 | Relay stopped → banner within 2 minutes and edge answers 480; restart clears it | S | coder-opus |
| S16 | Console: push and relay screens, edge status, per-device push state, "test push" | R3, E2 | Test push reaches a lab iPhone | — | coder-pro |
| T5 | iOS tests: XCTest UI flows on the simulator; real-device push wake-up suite (1,000 pushes) | I5 | Report attached to the release | — | coder-pro |
| T6 | Edge interop suite in CI: wake-up, cancel during wake, two devices, relay down | E4 | Runs in Linux CI with a fake relay | — | coder-pro |
| P1 | App Store publication (conditions below) | I6, R2 | App approved; listing live | — | coder-pro |

**App Store conditions (P1).**
- **Name.** Trademark and store-name check for "Hail" (USPTO, EUIPO, WIPO, App Store and Play name
  availability). Unresolved; it blocks the first submission. Rename before submission if it fails.
- **Demo server for the reviewer.** Run by the owner in production mode (never dev mode), with a
  dedicated reviewer account and a random password given in the review notes, a provisioned account on
  a demo Asterisk with an echo-test number and a number that calls the reviewer back (to show an
  incoming CallKit call), edge and relay enabled, no real user data. It must be up during every review,
  including each update; the reviewer password is rotated after each review.
- **Privacy policy** at a public URL: what the app and the publisher's relay process (SERVER S-ADR-5
  table), that everything else is held by the organisation running the server, contact of the data
  controller (the owner). App Privacy answers match it.
- **Declarations.** Background modes `voip` and `audio`; microphone usage string; export compliance
  answers for standard TLS/SRTP encryption (whether an annual self-classification report is needed:
  unverified); the China storefront excluded, following Apple's restriction on CallKit apps there
  (current state to verify). The app creates no accounts in-app, so the in-app account deletion rule
  should not apply (to verify).

## 6. Stage 3 and stage 4

Stage 3, sliced in detail when stage 2 closes (risk in brackets):
- **Windows**: W1 build, WASAPI and device hot-plug (N); W2 Credential Manager (S, N); W3 URI handlers,
  signed MSI, updater (S).
- **Linux**: L1 desktop build, PipeWire/PulseAudio devices (N); L2 Secret Service, URI handlers,
  signed deb/rpm, Flatpak, AppImage (S).
- **Android**: A1 Kotlin bindings (N); A2 shell, Custom Tabs and App Links (S); A3 Core-Telecom and audio
  (N, C); A4 FCM through the relay (S, C); A5 Keystore secrets (S); A6 persistent-connection mode (C);
  A7 Play publication: Data safety form, foreground-service and full-screen-intent declarations, demo
  access (—); A8 Android screens (—).
- **Sign-in**: S17 OIDC broker with presets (S); S18 Kerberos server (S, N); C13 Kerberos clients on
  macOS, Windows, Linux (S, N); S19 LDAP bind (S); S20 TOTP (S); S21 device-code grant and client flow
  (S); S22 DPoP with hardware-backed keys (S, N); S23 admin API tokens (S).
- **Media**: M2 ICE (C); M3 DTLS-SRTP (S); M4 desktop video VP8/H.264 (N); M5 mobile video through OS
  codecs (N); M6 3-way conference on a Rust audio graph (N, C); M7 local recording (N); M8 BLF (—).
- **Product**: P2 synced history; P3 quality reports and dashboards; P4 LDAP/CardDAV directory sources
  (S); P5 HID headsets (N); P6 global hotkeys; P7 auto-update policy (S); P8 MDM managed config; P9 Helm
  chart; P10 account templates; P11 ephemeral credentials (S); P12 dial plan; P13 `helpdesk` and
  `auditor` roles (S); P14 SIP profile extras from SERVER 6.1; P15 UI translations through OwnLate
  (coder).

Stage 4: the list in §1, sliced at the end of stage 3.

## 7. Test strategy

- **Unit**: pure modules (call reducer, policy merge, parsers, challenge steps) carry most logic and
  most tests.
- **Interop lab** (`interop/`, Podman): Asterisk, FreeSWITCH, Kamailio as PBX/registrar; edge, coturn
  and a fake relay from stage 2; Keycloak, OpenLDAP and a KDC from stage 3. SIPp scenarios for
  registration challenges, re-INVITE, REFER/NOTIFY, early media, 491 glare, TCP connection reuse;
  baresip as an independent far end.
- **Headless calls**: `hail-cli` drives the real core with file-based audio, so CI needs no sound card.
- **Audio quality**: ViSQOL scores on reference speech; netem impairments (5 % loss, 60 ms jitter);
  regression thresholds per codec.
- **Security**: fuzzing (T4), redaction tests, authorisation matrices, dev-mode guard tests (S15), relay
  signature and quota tests (R1), dependency and licence gates on every PR.
- **CI matrix**: Linux runs the lab and E2E; macOS runs unit tests, the engine against a local baresip
  far end, and packaging. Stage 2 adds the iOS simulator for CallKit UI flows; VoIP push delivery cannot
  be tested on the simulator, so push wake-up runs on real iPhones before each release. Stage 3 adds
  Windows runners and an Android emulator with Google APIs.
- **Pre-release manual matrix**: FreePBX, a hosted PBX, a commercial SIP trunk provider; macOS on Apple
  silicon and Intel; iPhones on Wi-Fi and LTE; USB and Bluetooth headsets. Windows 11, Ubuntu LTS and
  Fedora with PipeWire from stage 3.

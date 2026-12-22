# Hail client bridge (desktop webview and `hail-cli` over the core)

Status: decided 2026-12-06 (architect). Binds D2, D3, D7, C12 and the new slices C14–C18 below.

## 1. Layering (ADR-7)

Every module of `hail-core` (auth, provisioning, accounts, call_model, audio, diagnostics, history, directory)
says "the executor owns the I/O", and no executor exists: the only code that connects `hail-sip` to
`AccountEngine`, `AudioRouteSink` and the call model lives in tests. `hail-core` depends on `hail-sip` only as a
dev-dependency and stays that way.

**Decision.** A new crate `crates/hail-client` (depends on `hail-core`, `hail-sip`, `hail-proto`) is the
application layer and the only executor. It holds:

- `Client::start(ClientConfig)`: core, secret store (`open_secret_store(choice)`; the choice comes from the
  front end), SIP engine, `AccountEngine` and `AudioRouteSink` adapters over `SipEngine`, manual accounts,
  session restore at start, provisioning after sign-in (`ManualAccounts::follow` / `standalone`).
- One actor task that owns all mutable state (sign-in flow, call model, mute flags, notices) and is the only
  publisher of the state stream (section 3). Engine events, core events and requests enter it through one
  channel, so order is defined in one place.
- `Request` (serde enum, tag `cmd`, section 5) and `Client::execute(Request) -> Result<serde_json::Value, ErrorCode>`:
  the single dispatch table. The Tauri commands and `hail-cli` both call it; neither contains domain logic.
- `wire` module: the serialisable state, stream messages and error codes. TypeScript types in
  `apps/desktop/src/backend/tauri/contract.ts` mirror it; a test in `hail-client` pins the JSON of a sample state
  (`tests/fixtures/wire/*.json`), and a vitest parses the same fixtures.

Rejected: the executor inside `hail-core` (would make every core test link the native engine); a copy per front
end (two executors drift, C12 and D3 would re-solve the same history and sign-out gaps). Mobile bindings
(UniFFI, stage 2) wrap `hail-client` too.

## 2. Transport

- **Requests:** one Tauri command per `Request` variant (names in section 5), so capabilities can grant them
  per window. Each command checks the window label (`require`, as today), validates shape and size, builds the
  `Request` and awaits `Client::execute`.
- **State stream:** a Tauri `Channel`, not global events. `state_subscribe(onMessage: Channel)` (main) and
  `incoming_subscribe(onMessage: Channel)` (incoming). The first message is always a full `snapshot`; one
  subscriber per window label, a new subscribe replaces the old one, a failed send drops the subscriber.
  Channels deliver in order and only to the invoking webview, so no window needs `core:event:allow-listen`
  for core state (the incoming window never gets it). `hail://core-event` is retired in D9;
  `hail://dialer-prefill` (D6) stays as is.
- **Completion order:** in Rust a request resolves only after the stream message that reflects its effect has
  been handed to the channel. The UI never polls after a command. In the webview this does not order the
  channel callback before the command's promise: Tauri 2.13 delivers a channel message of 8192 bytes or more
  through a separate fetch (`tauri/src/ipc/channel.rs`), so a snapshot, an `accounts` slice or an `audio`
  slice can arrive after the promise has resolved. Open until D2 (ROADMAP D9-open): either the UI never treats
  the state as updated when a promise resolves, or a command returns the `rev` it produced and the UI waits
  for `lastRev ≥ rev`.
- **iOS (UniFFI):** `hail-ffi` carries the same JSON as `hail-cli`. A request is a JSON object with the keys `cmd` and `args` only, at most 64 KiB, handed to `Client::execute`; the answer is the JSON result or a `CoreError` with one of the codes below. `subscribe` takes a foreign `StateListener`; its `on_message` receives the `snapshot`, `slice` and `notice` strings of this section from one Rust thread, in order, and must return quickly. There is one core per process. The Swift `Store` keeps the last `rev` and applies the rules of section 4; commands never change it optimistically. The window rights of section 6 do not apply there: the app has one window. `start_core` takes an optional foreign `BrowserLauncher` (`launch(url, callback_scheme) -> bool`, called on a blocking core thread, returns whether the web sheet started; `close(url)`, called on any core thread, must not block and closes the sheet opened for `url` if it still shows); `browser_callback(url)` hands the callback URL of that sheet back to the core and `browser_failed()` reports that the sheet failed (see "Browser sign-in on iOS" in section 5). `CoreSettings` also carries `start_in_background` (default `false`, so the core starts in `foreground` as before; `true` starts it in the `background` phase with every line released, for a launch by a push) and `direct_push_issuers` (default empty: at most 8 bare `http` or `https` origins, each at most 256 bytes, with no path, query, fragment or user info; anything else fails `start_core`); see the CORE-2 notes in section 5.
- **Errors:** bare snake_case strings (existing contract extended): `failed`, `stopping`, `invalid_argument`,
  `forbidden`, `busy` (a sign-in step or export is already running; a `push_wake` past its limits: a second
  wake for a line within 1 s, or too many open or queued wake windows), `not_found` (unknown or stale id),
  `refused` (state rule: call model `CommandError`, manual-account policy, wrong phase), `not_signed_in`,
  `unavailable` (no engine, no audio backend), `already_exists` (export file), `cancelled`. Details that the
  user must read (sign-in failures, server step errors) travel in the state, never in error text.

## 3. State

`WireState` (camelCase JSON). The core sends facts and timestamps; the UI derives presentation.

```
rev: number                       // +1 per message, per Client
core: { status, dataDirReady }
secretStore: { backend: "data_protection_keychain"|"secret_service"|"login_keychain"|"memory"|"ephemeral",
               reason: string|null }             // banner for ephemeral and login_keychain
session: { kind: "none"|"signed_in"|"personal_only", revoked: boolean,
           server: { domain, name, devMode }|null, reachable: boolean }
user: { name: string, email: string, id: string|null, avatar: string|null }|null
                                  // the signed-in user from the profile; null until the first profile and after sign-out;
                                  // avatar is the opaque picture token, null when there is none
signIn: { step: "address"|"resolving"|"methods"|"challenge"|"browser"|"provisioning"|"failed",
          address: string, domain: string|null, organisation: string|null,
          methods: [{ id, label, kind: "challenge"|"browser"|"unsupported" }],
          challenge: { stepId, message: string|null, error: { code, message }|null,
                       fields: [{ name, label, kind: "text"|"secret"|"otp"|"choice", required,
                                  options: [{ value, label }]|null }] }|null,
          failure: "not_found"|"tls"|"offline"|"needs_update"|"unavailable"|"rejected"|"timed_out"|null,
          requiredVersion: string|null, busy: boolean,
          retryAfterSecs?: number }      // only while a step waits for the server's Retry-After
accounts: [{ id, kind: "provisioned"|"manual", label, address, authUser: string|null, locked: boolean,
             status: "registered"|"registering"|"failed"|"waiting_network"|"off_by_policy",
             registrationFailure: { reason: "credentials"|"forbidden"|"limit"|"not_found"|"tls"|"server"|"other",
                                    status: number|null, text: string|null }|null,   // see "Implementation notes (REGFAIL)"
             manual: ManualDetails|null }]       // no password, ever
manualPolicy: "allow"|"deny"|"allow_domains"|"view_only"   // view_only: listed and registered, no add or edit
calls: [{ id, line, accountId, direction, peer, displayName: string|null, phase, media, remoteHold,
          muted, ending, startedAtMs, answeredAtMs: number|null,
          transfer: { kind: "none"|"blind"|"consulting"|"attended", stage: string|null, consultId: string|null },
          consultFor: string|null, transferRequest: { id, target }|null }]
lastCallFailure: { seq: number, peer: string, accountId: string,
                   reason: "rejected"|"busy"|"no_answer"|"failed"|"network"|"other",
                   status: number|null }|null     // memory only, one value, see "Implementation notes (CALLFAIL)"
doNotDisturb: boolean
audio: { available: boolean, inputs: [{ id, name }], outputs: [{ id, name }],
         capture: Role, playback: Role, ring: Role }   // Role = { choice: "default"|id, active: id|null }
diagnostics: { trace: { on: boolean, expiresAtMs: number|null },
               stats: { [callId]: CallStatsWire } }    // every field nullable = not reported
history: { rev: number, seenUntilMs: number }
```

Not in the state; queried on demand: history pages, directory search, export. UI-only, never sent: focused
call, `nowMs` and every duration (from `startedAtMs`/`answeredAtMs`), the 60-sample loss and jitter series,
`dtmfSent` echo, quality level (from MOS: ≥ 4.0 good, ≥ 3.6 fair, else poor; no MOS means no indicator),
`newMissedCount` (first history page against `seenUntilMs`), the last command error. Mock-only sign-in steps
(`locked`, `change`, `otp`) are a `challenge` step with an error or an `otp` field.

### Call sounds

- The webview plays key tones (DTMF pairs, 120 ms) and a local ringback with WebAudio and no audio files. The
  wire `phase` of an outgoing call reaches the UI as `Call.signalling`: `calling`, `ringing` (`ringing` on the
  wire) or `early-media` (`early_media`), and `null` for incoming and established calls.
- Ringback plays while an outgoing call is `ringing`, no call is `early-media` and no call is being talked on;
  it stops at once on `early-media`, answer, hang-up and unmount. The main window plays no incoming melody.
- The incoming melody plays only in the incoming-call window: a 523 + 659 Hz double ring (two 400 ms bursts
  with a 200 ms gap, then 2000 ms of silence, gain 0.18, 15 ms fades), repeated for as long as the list
  `incoming` has a call, one melody however many calls ring and whatever their `waiting` flag says (the core
  sets `waiting` when any other call exists, so it cannot tell an established call from another ringing one).
  It stops with a 30 ms fade when the list empties (answer, decline, cancel by the caller) and when the window
  goes away. It is silent when the ringtone switch is off or `settings.doNotDisturb` is on (the core refuses
  calls in do not disturb, so the incoming channel, which does not carry that flag, never lists them). The
  switch is followed live: turning it off in the settings of the main window silences a melody that is
  playing in the incoming window at once (the `storage` event of the shared `localStorage`), and turning it on
  starts the melody if a call is still ringing.
- A call-waiting beep for a call that comes in during a conversation is not done: it needs a wire field that
  says an established call exists, which the incoming channel does not carry yet.
- WebAudio plays on the system default output: the Hail output device setting does not apply to these sounds,
  including the incoming melody. Choosing the exact device is done in the core later.
- The four switches (key tones, ringback, ringtone, ringback region) are webview preferences in `localStorage`
  under `hail-desktop-sounds`, shared by the windows of one origin, like the language and the theme; they are
  not in `WireState`.
- The last choice in the keypad list "Call from" is a webview preference in `localStorage` under
  `hail-desktop-call-from` (the account id), not in the profile, not on the server and not in `WireState`. It
  is used for every outgoing call that has no account of its own (keypad, directory, favourites); a call back
  from the history keeps the account of the entry. A saved id that is no longer among the accounts is ignored:
  the first registered account is used, then the first account. A saved account that is not registered stays
  chosen and the call button shows the usual reason.

## 4. Stream messages, order, resync

```
{ type: "snapshot", rev, state: WireState }
{ type: "slice", rev, slice: "core"|"secretStore"|"session"|"user"|"signIn"|"accounts"|"calls"|"lastCallFailure"|"audio"|"diagnostics"|"history"|..., value }
{ type: "notice", rev, notice: { kind: "incoming_refused"|"call_ended"|"transfer_completed"|"transfer_failed"
                                       |"command_failed"|"transfer_requested"|"wake_expired", ... } }
{ type: "incoming", rev, calls: [{ callId, name: string|null, number, accountLabel, waiting }] }  // incoming channel only
```

- A slice replaces that part of the state whole (calls ≤ 8, accounts ≤ 32 + provisioned, devices ≤ 256), so no
  deltas and no merge rules. Stats slices are sent at most once a second.
- `rev` is strictly increasing within one `Client`. The UI keeps the last `rev`; a message with `rev ≤ last` is
  dropped; a gap (`rev > last + 1`) makes it call `state_subscribe` again, which starts with a fresh snapshot.
- `CoreEvent::EventsSkipped` and `EngineEvent::EventsSkipped` inside the client: take an engine snapshot, feed
  `Terminated` for calls that no longer exist (CALL-MODEL.md), recompute every slice and send one `snapshot`.
- A notice carries `rev` and follows the same rules as a slice: a notice with `rev ≤ last` is dropped, a gap makes the UI subscribe again, an accepted notice advances `last`. A notice changes no part of the state. The Rust client emits only `wake_expired` so far (`{ kind: "wake_expired", accountId, wakeId }`, see the CORE-2 notes in section 5); the desktop backend and the iOS `Store` already apply these rules to notices and ignore a kind they do not know.

## 5. Requests

All ids are strings (call ids decimal). Windows: M = main, I = incoming. Result `null` unless stated.

| Command | Args | Result | Windows | Notes |
|---|---|---|---|---|
| `core_start`, `core_status` | — | status | M | existing |
| `state_subscribe` | channel | null | M | snapshot first |
| `signin_discover` | `{ address }` | null | M | ≤ 512 bytes; `busy` while a step runs; outcome in `signIn` |
| `signin_choose_method` | `{ methodId }` | null | M | browser flow: the core builds the URL from the discovered `Server` and opens it with `SystemBrowser` (the app's `BrowserLauncher` on iOS) |
| `signin_answer` | `{ stepId, values: { [name]: string } }` | null | M | names must be the current step's fields; ≤ 16 values, ≤ 1024 bytes each |
| `signin_back`, `signin_cancel`, `signin_restart` | — | null | M | cancel ends challenge or browser wait and resolves a pending request with `cancelled` |
| `signin_skip` | — | null | M | personal-only mode |
| `session_sign_out`, `session_ack_revoked` | — | null | M | |
| `accounts_retry` | — | null | M | provisioning and manual `sync_now`; while the stored session is restoring or unrestored it restarts the restore instead (see below) |
| `manual_create` | `ManualInput` | `{ id }` | M | password required |
| `manual_update` | `{ id, input: ManualInput }` | null | M | password optional (kept when absent) |
| `manual_delete` | `{ id }` | null | M | |
| `call_dial` | `{ accountId, target }` | `{ callId }` | M | target ≤ 256 bytes, no control chars; client turns digits into a URI on the account's domain, `sip:`/`tel:` through the D6 parser |
| `call_answer`, `call_decline` | `{ callId }`, `call_decline` also `busy?` | null | M, I | I: only a call in phase `incoming`, else `not_found`; for a call that left that phase after the bridge check, the actor answers as in the C16 notes below; `busy` see the I4c notes |
| `call_hangup`, `call_hold`, `call_resume` | `{ callId }` | null | M | |
| `call_set_mute` | `{ callId, muted }` | null | M | executor state + engine command (C17), not the reducer |
| `call_dtmf` | `{ callId, digits }` | null | M | `[0-9*#A-D]`, ≤ `MAX_DTMF_DIGITS` |
| `call_transfer_blind` | `{ callId, target }` | null | M | |
| `call_consult_start` | `{ callId, accountId, target }` | `{ callId }` | M | |
| `call_transfer_complete`, `call_consult_cancel` | `{ callId }` | null | M | |
| `call_transfer_request_accept`, `..._reject` | `{ transferId }` | null | M | |
| `call_set_dnd` | `{ enabled }` | null | M | |
| `audio_select` | `{ role: "capture"|"playback"|"ring", device: "default"|id }` | null | M | id must be in the current list |
| `audio_session` | `{ active }` | null | — | iOS: the CallKit audio session was activated or deactivated; see the I4c notes |
| `diagnostics_set_trace` | `{ enabled }` | null | — | stage 3, with C18: no command, permission or switch until the SIP trace has a source |
| `diagnostics_export` | — | `{ fileName, bytes, logsTruncated }` | M | Rust opens the save dialog; `cancelled`, `already_exists` |
| `history_page` | `{ cursor?, search? }` | `{ entries, nextCursor }` | M | HISTORY.md limits |
| `history_delete` | `{ id }` | null | M | |
| `history_clear`, `history_mark_seen` | — | null | M | seen mark is a plain setting |
| `directory_search` | `{ text, cursor?, limit? }` | `{ status: "ok", entries, nextCursor } \| { status: "rate_limited"\|"unavailable", retryAfterSecs } \| { status: "superseded" }` | M | |
| `dialer_take_prefill` | — | prefill or null | M | D6, unchanged |
| `incoming_subscribe` | channel | null | I | `incoming` messages only |
| `window_hide_incoming` | — | null | M, I | existing |
| `app_lifecycle` | `{ phase: "foreground"\|"background" }` | null | — | iPhone app only (I9); see below |
| `push_wake` | `{ accountId, wakeId }` | null | — | iPhone app only (CORE-2): a push woke the app for this edge line; see below |
| `push_register` | `{ token, environment: "sandbox"\|"production", hpkePublicKey, model?, osVersion? }` | null | — | iPhone app only (CORE-2): the APNs device token, sent on every launch; the core sends it to the server; see below |

Implementation notes (C14):

- `Request` covers the rows above except `core_start` (that is `Client::start`), `state_subscribe` (that is
  `Client::subscribe`), `incoming_subscribe` (comes with C16 and D3), `dialer_take_prefill` and
  `window_hide_incoming` (desktop shell commands that never reach the client).
- A command without args accepts a missing `args`, `null` or `{}`; any other value does not parse as a
  `Request`.
- The stored session is the plain setting `session.issuer` (text: the issuer URL). At start the client reads it
  and restores the refresh token stored for that issuer; C15 writes it after a sign-in and deletes it on
  sign-out. A restore that cannot reach the server leaves `session` signed in with `server: null` and
  `reachable: false`; there is no automatic retry yet. `accounts_retry` reads the setting again and restarts the
  restore; it resolves after the restore and the manual access binding it starts, with `failed` while the server
  stays unreachable. A retry during a restore waits for that restore.
- Manual requests (`manual_*`) and `accounts_retry` run one at a time in the order the actor received them, after
  any manual access binding in flight (`standalone` or `follow`). While a stored session is still being restored
  manual access is unresolved, so `manualPolicy` is `deny` and a manual request is refused with `refused`.

Implementation notes (D9):

- Before `core_start` every client command, `state_subscribe` and `incoming_subscribe` answer `unavailable`;
  after the bridge has closed (app exit) they answer `stopping`.
- Limits checked in the bridge before a `Request` is built, on top of the per-command limits above: every
  string and object key ≤ 1024 bytes, arrays and objects ≤ 32 entries, nesting depth ≤ 3; `id`, `accountId`,
  `transferId`, `methodId`, `stepId` non-empty, ≤ 128 bytes, no control characters; `callId` 1 to 20 ASCII
  digits. A refusal is `invalid_argument`; the log names the command, never an argument value.
- An `incoming` message carries the `rev` of the state it was derived from and is sent only when the ringing
  list changes, so gaps in its `rev` are normal and never mean a resync.
- `call_answer` and `call_decline` from the incoming window check the ringing list mirrored by the bridge, not
  the actor; see ROADMAP D9-open.
- The desktop `AuthConfig` (used by D2): `Transport::Tls`, the browser wait is 600 s, `ClientInfo.core` is the
  desktop version.
- An unknown `HAIL_SECRET_STORE` in a debug build or a preview build fails `core_start` (`failed`); other release
  builds ignore the variable.
- `TauriBackend` keeps every wire value of `signIn` and of the account status (D2 removed the lossy mappings
  of D9): account `registering` is its own status, a `choice` field keeps its kind, options and `required`,
  and `signIn.failure` and `busy` reach the screens as they are, next to the step the screens already render.
  A `failed` step still picks that screen by its failure (`not_found` the address with the error, `tls`,
  `offline` and `unavailable` their screens, `needs_update` the update screen, `rejected` and `timed_out`,
  which discovery does not produce today, the plain address step); `rejected` is never shown as `notfound`.
  `retryAfterSecs` becomes a local deadline (`retryAtMs`) when the `signIn` part arrives. The sign-in actions of `TauriBackend` neither wait for nor read a command's result; the
  screens follow the state stream. A command error other than `cancelled` reaches the error banner as its
  code, never with argument text.
- The secret store banner: `secretStore.backend` maps to `ephemeral` (`ephemeral`, and `memory`, whose
  secrets are gone after the app stops too; with the `reason` of `ephemeral`), `login-keychain` or `system`
  (the data protection keychain or the Secret Service, no banner).

Implementation notes (C15):

- Sign-in requests run only without a session (`session.kind` `none` or `personal_only`), otherwise `refused`.
  While a discovery, a step or a browser wait runs, `signIn.busy` is true and another `signin_discover`,
  `signin_choose_method` or `signin_answer` is `busy`. Each of them resolves when its step has ended, with
  `null` whatever the outcome; the outcome is in `signIn`. A browser `signin_choose_method` stays pending for
  the whole wait. `signin_back`, `signin_cancel`, `signin_restart` and `signin_skip` end a running step and
  answer its request with `cancelled`; during `provisioning` back, cancel and restart are `refused`.
- `signin_discover` refuses an address longer than 512 bytes as sent (before white space is trimmed) or one
  `ServerAddress::parse` does not accept with `invalid_argument`; `signin_answer` refuses more than 16 values or
  a value longer than 1024 bytes the same way, before anything is sent. While it resolves, `domain` is the host
  typed; after discovery it is the host of the issuer, which C6 has checked against the origin the document
  came from, so after a redirect or an SRV lookup it can differ from the host typed. `organisation` is the
  server's name. A discovery failure is
  step `failed` with `failure`. Errors after discovery return to step `methods` with `failure`: a step this
  version cannot render is `needs_update`, a refused or ended challenge or browser callback `rejected`, a
  browser that does not open `unavailable`, a browser wait that times out `timed_out`. A wrong password
  stays on the step with the server's `error`; a network failure keeps the step with `failure` `offline` or
  `tls`.
- A step answered with `temporarily_unavailable` (a rate limit or a server that is briefly unavailable)
  keeps the step with `failure: "unavailable"` and `busy: true` until the server's `Retry-After` (10 seconds
  without one, at most 5 minutes) has passed; as for a running step, `signin_discover`,
  `signin_choose_method` and `signin_answer` before that are `busy`, while back, cancel, restart and skip
  leave the step. During that wait `retryAfterSecs` carries the seconds left when the state was published,
  rounded up to a whole second, from 1 to 300; the UI counts down from it locally and does not wait for a
  new value. Outside that wait the field is absent.
- The browser URL is built by C6 from the discovered server; the client opens it only when it is on the
  issuer's origin over `https` (or `http` on a loopback host). It never reaches the state.
- Browser sign-in on iOS: `AuthConfig.redirect` is `RedirectMode::App { uri }` with
  `dev.globalart.hail:/oauth/callback` (the URI registered for `hail-ios`, SERVER.md); desktop and `hail-cli` keep
  the default `RedirectMode::Loopback`. In app mode the browser step opens no loopback listener and sends the
  registered URI as `redirect_uri`. The core opens the URL through the `BrowserLauncher` the app passed to
  `start_core`; the app runs `ASWebAuthenticationSession` with that callback scheme and an ephemeral browser
  session. The host completes the step by passing the callback URL to `browser_callback`, which turns it into
  `Request::SigninBrowserCallback`, a variant that never deserializes (like `DiagnosticsExportTo`, section 8): no
  JSON request, from Swift or from `hail-cli` stdin, can name a callback. `hail-ffi` refuses a URL over 8 KiB
  with `invalid_argument`. Without a browser step waiting for it the request is `refused`, and so is a second
  callback for the same step; a delivered callback answers `null` and its outcome is in `signIn`. The waiting
  step checks it as the loopback listener checks its request: the part before `?` byte-equal to the
  registered URI (so no host, no other scheme or path, no extra segment), no fragment, every parameter once,
  `state` compared in constant time, `iss` equal to the issuer, then `code` or `error`. A failed check ends
  the step as `rejected`; an `error` ends it as an OAuth refusal (`rejected`, or `unavailable` for
  `server_error` and `temporarily_unavailable`); the wait has the same timeout as the loopback one. The
  user's Cancel in the sheet is `signin_cancel`. Any other sheet error is `browser_failed`, which builds
  `Request::SigninBrowserFailed` (it never deserializes either) and follows the same rules as a callback:
  `refused` without a waiting step or after a first result. A sheet that fails, or that does not start
  (`launch` returns `false`), is a browser that does not open. A password (`challenge`) method whose
  browser does not open falls back to the in-app form, on the desktop too; a `browser` method returns to
  the methods with `unavailable`. Whenever the step stops waiting for the sheet (a result, cancel, restart,
  skip, the timeout, a core stop), the core calls `close(url)` with the URL it opened, and calls it again
  after `launch` returns when the wait ended while `launch` ran; the app closes the sheet only while it
  still shows that URL. Without a launcher the iOS core reports no browser, so password methods use the
  in-app form; with one, they use the web sheet like the desktop browser.
- After a sign-in `signIn.step` is `provisioning` until the provisioning status leaves `Starting`; the session
  is `signed_in` from the start of that step. The request resolves after `session.issuer` is written; when it
  cannot be written the request is `failed` and the new session is signed out as by `session_sign_out`.
- `session_sign_out` runs after the manual requests queued before it, wipes through `Provisioning::sign_out`
  and removes `session.issuer`; the session then is `personal_only`. When the refresh token cannot be deleted
  the request is `failed`, `session.issuer` stays and the session is unrestored, so another sign-out deletes
  it. With an unrestored stored session, or when the provisioning of the session has already stopped, the
  client wipes the issuer's data on this device without the server (`wipe_without_session`, see
  PROVISIONING.md), then deletes the stored refresh token and the setting; the server is not told, so that
  token stays valid on the server until it expires or an administrator revokes the device (DESIGN.md
  "Revocation"). When a part
  of that fails the request is `failed`, the setting stays and the session is unrestored. A stored session
  whose refresh token is missing is wiped the same way when it is restored (at start or by `accounts_retry`)
  and its setting removed; the session then is `none`. A revoked session stays `signed_in` with `revoked: true`
  (its stored issuer is removed at once) until `session_ack_revoked` or `session_sign_out` makes it
  `personal_only`. `signin_skip` makes it `personal_only` too; it is not stored.
- `Client::shutdown` lets a sign-out that is running finish first, for at most `SIGN_OUT_STOP_WAIT` (35 s:
  the 30 s request timeout of the auth client plus 5 s), then stops. A sign-out cut off there answers
  `stopping` and keeps whatever it had not yet deleted, the setting included, so the next start restores or
  wipes the session. A front end with a shorter exit deadline cuts the sign-out off earlier.
- Known gap: C6 saves the refresh token before the actor writes `session.issuer`, and the setting cannot be
  written earlier (a cancelled sign-in would overwrite the setting of the running session). A sign-in cut off
  between the two (cancelled at that moment, or the process ends) leaves a refresh token without the setting.
  The secret store cannot list its keys and nothing else names that issuer, so the client never finds it: the
  token stays in the store, and valid on the server until it expires or the device is revoked, until a sign-in
  to the same issuer replaces it.

Implementation notes (D4 bridge):

- On top of the D9 limits the bridge refuses with `invalid_argument`, before the request is built: a
  `manual_create` or `manual_update` input whose `label`, `displayName`, `username`, `authUser` or `domain`
  holds a control character, or whose `password` is empty, longer than 256 bytes or holds a control
  character; an `audio_select` `device` that is empty or holds a control character. Everything else about
  the input is the core's rule (MANUAL-ACCOUNTS.md); a device that is not in the current list of its role
  (an output for `capture`, an input for `playback` or `ring`) is `not_found`.
- `TauriBackend`: `addPersonalAccount` sends `manual_create` with the password; `updatePersonalAccount` sends
  `manual_update` without `password` when the field is empty, so the stored one is kept; `removeAccount`,
  `retryRegistration` and `setAudioInput`/`setAudioOutput`/`setAudioRinger` (`"default"` or a device id) map
  to `manual_delete`, `accounts_retry` and `audio_select` with role `capture`, `playback`, `ring`. Empty
  optional fields go out as `null`. A refusal shows as an error: `invalid_argument` as `invalid-account`,
  `refused` of a manual request (also `manual_create` and `manual_update` under `view_only`) as
  `personal-accounts-off`, any other code as `core-failed` with the code as
  detail. `AudioState` carries `available` and the choice of each role (`inputChoice`, `outputChoice`,
  `ringerChoice`: `"default"` or an id) next to the active device; `Account.manual` carries the details of a
  manual account (no password) for the edit form.
- Open for the D4 screens: an edit that changes `domain` or `port` without a password keeps the stored one
  (MANUAL-ACCOUNTS.md), so it would be sent to the new host; the edit form must ask for the password again
  when the domain or port changes. A device whose id is literally `default` cannot be chosen, since the wire
  reserves `"default"`. A `refused` that is not the deny policy (the 32 account limit, an unrestored session,
  a delete) and the codes `not_found`, `unavailable`, `failed` have no precise `BackendErrorCode` yet. That a
  device change applies mid-call is a manual check until the call runner (C16) is in main.

Implementation notes (D5-bridge):

- `history_page` returns up to 200 entries (`MAX_PAGE_ENTRIES`) newest first: `{ id, kind:
  "outgoing"|"answered"|"missed"|"rejected", peer, displayName, accountId, startedAtMs, durationMs, connected,
  reason, sipStatus }`. `nextCursor` is the core's `HistoryCursor` as text; a cursor that does not parse, a
  search over 64 characters or with control characters is `invalid_argument`. `history_delete` takes the
  decimal id of an entry (`invalid_argument` otherwise, `not_found` when it is gone); `history_clear` removes
  every entry on the device.
- `history.rev` moves on `HistoryChanged`, on skipped core events, and before a delete or clear that removed
  something resolves, so one edit can move it twice. `history_mark_seen` stores the wall clock in
  milliseconds as the plain setting `history.seen_until_ms` (never lower than the mark it replaces) and
  resolves after the slice with the new `seenUntilMs`; the client reads the setting before the first snapshot.
- `directory_search` runs over a `Directory` opened with each session. `limit` defaults to 20. Without a
  session or after a revocation it is `not_signed_in`; while a stored session restores, stays unrestored or
  signs out it is `{ status: "unavailable", retryAfterSecs: null }`, as is a network failure.
  `retryAfterSecs` is whole seconds rounded up, `null` when the server named no wait. A refused query or
  cursor is `invalid_argument`, an ended session `not_signed_in`, other failures `failed`. The search text and
  cursors are not in `Debug` output or logs.
- A directory entry is `{ id, name, extensions, email, department, avatar, source }`. `avatar` is
  the opaque picture token of the entry, `null` when the entry has none; older cores leave it out, and the
  webview reads a missing `avatar` as `null`.
- Bridge limits: history `search` and directory `text` at most 64 characters, history `cursor` 1 to 64 bytes,
  directory `cursor` 1 to 1024 bytes, `limit` an integer from 1 to 50 or null.
- `TauriBackend` loads the first history page on every snapshot and new `history.rev`, keeps `newMissedCount`
  as the missed entries of that page that started after `seenUntilMs`, and maps a rejected call to the
  outcome `rejected`.

Implementation notes (D5-screens):

- The history and directory screens read through `HailBackend.historyPage`, `deleteHistoryEntry` and
  `searchDirectory` (the snapshot's `history` only tells them to reload). The history screen marks the history
  seen while it is open and `newMissedCount` is above zero. The search text is debounced for 250 ms in the
  screen, trimmed, stripped of control characters and cut to 64 characters; the directory is searched from
  2 characters (the server's prefix rule; an empty `q` costs O(N) per page); nothing of the text is logged or put
  in the address.
- `superseded` is dropped without a message. `rate_limited` and `unavailable` show a countdown from
  `retryAfterSecs` and keep the field usable; the retry button waits for the countdown. A rejected command shows
  the generic failure with a retry. Calling back from history uses `placeCall` with the account of the entry only
  (changed by D3-bridge, see below).
- Favourites and the voicemail badge stay out of the screens (no star button in the directory); the navigation
  entries for them are untouched.

  the generic failure with a retry. Calling back from history uses `placeCall` with the account of the entry
  only; when that account is gone or not registered the call button is disabled and the row says the account is
  not registered, with no fallback to another account; in the Tauri backend that is `not-available` until D3.
- Favourites and the voicemail badge stay out of the screens (no star button in the directory); their navigation
  entries (sidebar, compact tabs and bar, the second shortcut) show only in the mock backend.

Implementation notes (C16):

- Call commands go through the C5 reducer in the actor; while the engine is not running every call command is
  `unavailable`. Call and transfer ids are decimal without leading zeros: text that is not 1 to 20 ASCII digits
  is `invalid_argument`, an id the model does not know is `not_found`. Reducer refusals: `UnknownCall` and
  `UnknownTransfer` are `not_found`, `EmptyTarget` and `InvalidDigits` `invalid_argument`, the rest `refused`.
- Targets of `call_dial`, `call_consult_start` and `call_transfer_blind`: at most 256 bytes, no control
  characters, white space at both ends trimmed. With a `sip:`, `sips:`, `tel:` or `callto:` scheme the text
  goes through `hail_core::uri::parse`; without one it must be a number (digits, `*`, `#`, a leading `+`, the
  separators ` -.()`, at most 32 symbols; `*` and `#` only in a number without the leading `+`, and a `+`
  anywhere but first is `invalid_argument`). A `tel:` or `callto:` number may write `#` as `%23`. A number
  becomes `sip:<number>@<host of the account address>`, with the port of the account's own SIP server added
  when the account address has none and the server names a port (for an edge line the PBX's port, never the
  edge's), also when an outbound proxy carries the calls (the route still picks the first hop). In that user part `#` is written as `%23`
  (RFC 3261 does not allow a bare `#` there); the escaped user part must be at most 64 bytes. What the engine
  cannot carry is `invalid_argument`: URI parameters or headers, a SIP URI without a user part. After
  parsing, the user part of a `sip:` or `sips:` target must be 1 to 64 bytes (escapes counted as written) of
  ASCII letters, digits, `-_.!~*'()+` and the escape `%23`, so a dialled `#` number taken back from history
  dials again; anything else the parser accepts (`&`, `=`, `$`, `,`, any other escape) is `invalid_argument`. An unknown `accountId` is `not_found`; an account without an engine line, or whose
  registration is neither registered nor registering, is `unavailable`. A blind transfer uses the account of
  the call.
- The engine commands a request causes are submitted to the engine in the order the actor runs them; the
  request resolves after the engine has replied to all of them. It answers with the engine's error for the
  command on the call it names (`not_found` for a call the engine no longer knows, `refused` for a wrong
  state, `busy`, `unavailable` for a stopped engine); a failure of another command it caused (holding the
  other call) only reverts that call's state. `call_dial` and `call_consult_start` answer `{ callId }` once
  the engine has accepted the dial; a refused dial ends the call, which the history keeps as `outgoing`,
  reason `failed`.
- Mute is a per-call flag of the executor. It is set when the command is sent and reverted when the engine
  refuses it; a new call starts unmuted; an engine `MuteChanged` sets it while no mute command is in flight.
  Mute needs a call the engine knows that is not ringing and not ending, else `refused`.
- After `EventsSkipped` the engine snapshot is compared with every call the actor has not touched since it
  asked for the snapshot: a call missing from it ends (`Terminated`, history reason `other`), an established
  call takes the engine's hold state (a pending hold or resume completes once the engine reports it and stays
  pending while the engine still shows the old state), an outgoing call its setup phase, a ringing call the
  model does not know (and has not seen end lately) is fed as incoming, transfer requests are added or withdrawn
  and mute flags copied. Then one `snapshot` is sent. The engine snapshot carries no display name, so a call
  adopted from it has none; its own `IncomingCall` event, if still queued, is ignored because the model already
  knows the call, so the incoming window and the history show only the number for that call.
- History: on `CallEnded` the executor records the call (start: when it entered the model; connected: when it
  was first established; end: the client clock) through the queue that also runs manual requests and
  sign-out, so a record queued before a sign-out is wiped by it. A provisioned call is dropped when, at its
  end, the session it started in is no longer the signed-in session (signing out, signed out, revoked,
  another session) or is ending (`Provisioning::is_ending`: the server ended it and the wipe runs). A second
  end of the same call records nothing.
- A session the server revokes is wiped inside `hail_core::provisioning` before the client sees `Revoked`. When
  the client sees it, the same queue purges the history of that issuer once more after forgetting the session,
  so a record queued before the revocation, which may land after the wipe, is removed.
- The incoming window's list is derived by the bridge from `calls` in phase `incoming` that are not ending:
  `callId`, `name` (display name), `number` (peer), `accountLabel` (label of the call's account) and `waiting`
  (another call exists, as in CALL-MODEL.md). Answer and decline from that window are still checked against
  the bridge's list; in the actor they go through the reducer. `call_decline` is `refused` for a call that has
  left phase `incoming`. `call_answer` is idempotent while the call is answering and not ending (success, no
  second engine command) and `refused` once it is established or ending. A call that has ended is
  `not_found` for both.
- Not yet: stream notices, and calls that are live when the app exits (the actor stops before the engine, so
  they are not recorded).

Implementation notes (CALLFAIL):

- `lastCallFailure` tells the UI why the last outgoing call that never connected did not go through. The actor
  sets it where `Notice::CallEnded` is handled (`record_call`), before the history rule, so it does not depend
  on a history record. It is one value in memory: a new failure replaces the old one, nothing clears it, it is
  never written to disk. A change moves `rev` like any other part and travels as the slice `lastCallFailure`
  (`value` is the object or `null`).
- `seq` starts at 1 and grows by one for every failure of this `Client`, so the UI tells a repeat of the same
  reason and number from the one it already showed. `peer` is the call's peer as the engine reports it (a
  `sip:` URI for a dialled number), `accountId` the account of the call.
- A call is a failure only when all of this holds: it is outgoing, it never reached `established`
  (`CallRecord.answered` is false), it ended with `Rejected`, `Busy`, `NoAnswer`, `Failed`, `Network` or `Other`,
  and its status is not 487. `reason` is `rejected`, `busy`, `no_answer`, `failed`, `network` or `other` in that
  order. Never a failure: `LocalHangup` (the engine marks a hang up or cancel by the user as `LocalHangup` before
  it sends the CANCEL, so that is how a cancel by the user shows), `LocalReject`, `RemoteHangup`, `Transferred`,
  `AccountRemoved`, `EngineShutdown`, every incoming call, every call that was answered, and a 487 under any
  reason (the engine maps a received 487 to `NoAnswer`). The rule is one pure function, `classify` in
  `actor/call_failure.rs`, with a table test.
- `status` is the SIP response code of the failed call when it is 300 to 699: the code of `Rejected`, else the
  engine's `sip_status` (so a `busy` carries 486 or 600 and a `no_answer` 480 or 408 when the server answered,
  and a local timeout carries none). Anything else is `null`. The UI maps by `status` first, then by `reason`.
- Known gap: a hang up by the user before the engine has named the call, followed by a refused dial, ends as
  `Failed` and is reported.
- TS: `wireCalls.ts` parses `lastCallFailure` strictly: `seq` a non-negative integer, `peer` and `accountId` text,
  `reason` one of the six names, `status` null or an integer from 300 to 699 (and present); the field itself may
  be missing or null (no failure), anything else rejects the message. `applyWire` maps it to
  `AppSnapshot.callFailure` (`{ seq, number, accountId, reason, status }`, reason `no-answer` with a dash).
- The main window shows it as a banner (`shell/CallFailureBanner`, between the error banner and the secret
  store banner, `role="alert"`, title "Call didn't go through", body "{number}: {reason}" with the number
  through `displayNumber`). The reason comes from `status` first (404 not found, 484 incomplete, 401, 403 and 407
  not allowed, 480 and 408 no answer or unavailable, 486 and 600 busy, 488 and 606 media settings, 500 to 599
  server not available, any other 4xx or 6xx refused with the code), then from `reason`. `CallFailureProvider`
  (around the screens in `App`) keeps the highest `seq` that was closed, timed out (12 s) or overtaken by a new
  call (a call or incoming call id the window had not seen), so the banner does not come back for the same
  `seq` after a close, a route change or a repeated snapshot. The provider keeps no copy after a webview
  reload, so a failure still in the core's memory shows once more then. The incoming window has no provider and
  shows nothing. Mock scenarios `callfail-404`, `-484`, `-403`, `-503`, `-busy`, `-no-answer`, `-network`.

Implementation notes (REGFAIL):

- `registrationFailure` tells the UI why a line did not register, so it can show the real cause and a hint for it
  instead of one fixed text. The field is always serialised: an object only while `status` is `failed` because
  the PBX or the transport refused the SIP REGISTER, `null` in every other case (`registered`, `registering`,
  `waiting_network`, `off_by_policy`, and the failures decided on the line itself: needs an update, no
  credentials, refused by the server profile, failed to build).
- The client engine keeps the reply of the failed REGISTER (`RegistrationState::Failed { reason, detail }`)
  and `engine/registration.rs` (`fault`) turns it into a `RegistrationFault { kind, status, text }`. A status is
  the first three characters of the detail when they are digits followed by a space or the end, in 100 to 699.
- With a status: a phrase containing `maximum`, `max `, `max-`, `limit`, `exceed` or `too many` (any case) and a
  status of 400 or more is `limit`; otherwise 401 and 407 are `credentials`, 403 is `forbidden`, 404 and 604
  are `not_found`, 408 is a network failure, 500 to 599 are `server`, anything else is `other`. Without a status:
  a TLS verification failure is `tls`, a network error or a timeout is a network failure, the rest is `other`.
  A network failure is not sent: the account stays `waiting_network` and the engine retries it.
- 403 is ambiguous. A PBX answers a bare `403 Forbidden` both to a wrong password and, after a successful
  authentication, to a registration over the per-extension contact limit (Asterisk `max_contacts`). The client
  cannot tell them apart, so a bare 403 is its own reason `forbidden` and the UI names both causes. A reply that
  says the limit in words is `limit`.
- `text` is cleaned before it leaves the engine, so it never carries a host, an address or an identifier. With a
  status it is `NNN` followed by the reply phrase: the phrase is split on whitespace, tokens containing any of
  `@ . : / = ; < > [ ]` are dropped, in the others only ASCII letters, digits and `- ' ( ) ,` stay, the result
  is cut to 64 characters. Without a status it is the detail itself only when it is a strerror text of the form
  `Connection refused [111]` (a letter, up to 48 letters, spaces, commas, apostrophes or dashes, then a space and
  an errno of one to four digits in brackets); anything else is `null`.
- The field is additive. An older client ignores it. A newer client reads a missing field as `null` and an
  unknown `reason` as `other`.
- TS: `wire.ts` parses it strictly into `Account.registrationFailure` (`{ reason, status, text }` or `null`).
  The banner shows a hint per reason and the line `Server reply: {text}`; the account lists and the sidebar show
  a short label per reason; the diagnostics card lists every failed account with its reply.

Implementation notes (D3-bridge):

- The `call_*` routes and their limits came with D9; D3-bridge adds the tests that pin them per route: a
  `target` of `call_dial`, `call_transfer_blind` and `call_consult_start` over 256 bytes or with a control
  character, `digits` outside `[0-9*#A-D]` or over `MAX_DTMF_DIGITS`, an `accountId` or `transferId` against
  the D9 id rule and a `callId` that is not 1 to 20 digits are `invalid_argument` before a `Request` is built.
  A call command resolves after the `calls` (or `doNotDisturb`) slice it caused was handed to the main channel.
- TS `wireCalls.ts` parses `calls` strictly (`callContract.ts` mirrors `CallWire`): every field is required,
  enums are closed, call, consultation and transfer request ids are 1 to 20 digits, unknown fields are ignored.
  The `incoming` message is parsed the same way, `callId` included.
- `CallMirror` (`callState.ts`) maps `calls` onto the existing `AppSnapshot` types. A call in phase `incoming`
  that is not ending goes to `incoming` (with `accountLabel` and `waiting`, optional fields of `IncomingCall`),
  never to `calls`. In `calls`, sorted by line: a call that is not `established` is `ringing`; an established
  call whose media is `held` or `hold_pending` is `held`, or `consult-waiting` while it has a consultation;
  otherwise `talking`. `elapsedSeconds` counts from `answeredAtMs` against the webview clock, `heldSeconds`
  from when the webview first saw the call held; both are recomputed once a second while a call exists.
  `encrypted` is the reported media encryption when the stats carry one, else whether the account requires
  SRTP; `quality` comes from the reported MOS and is `null` without one, and the call screen then shows no
  quality indicator (live call stats come in stage 3, so this is every real call until then); `reconnecting` is
  always false.
  `transfer` is the first call with a consultation whose leg is listed. The focus is UI-only: a call that
  appears takes it, a focused call keeps it, else the first talking call, else the first call.
- `TauriBackend` actions: `placeCall` sends `call_dial` with `target` = the party's number, but only from an
  account that is in the snapshot and `registered`; otherwise it sends nothing and shows `account-unavailable`
  (the mock does the same). `answer`, `decline`, `hangUp`, `setDoNotDisturb` send their commands;
  `toggleHold` sends `call_hold` for live media, `call_resume` for held media and nothing while a hold or
  resume is pending; `toggleMute` sends `call_set_mute` with the opposite of the wire flag; `transferNow` sends
  `call_transfer_blind`; `transferTalkFirst` sends `call_consult_start` on the account of the call;
  `completeTransfer` and `cancelTransfer` send `call_transfer_complete` and `call_consult_cancel` with the
  original call of `transfer`. `focusCall` only moves the local focus.
- A repeated action sends nothing while its command runs: one command per action and call (answer and
  decline share one, as do complete and cancel), one `call_dial` and one `call_set_dnd` at a time. Keypad
  digits typed while a `call_dtmf` runs are queued (at most `MAX_DTMF_DIGITS`) and sent together after it
  succeeds; characters outside the keypad are dropped; `dtmfSent` echoes what the core accepted. A refused
  command shows `command-failed` with the code (`not_found`, `refused`, `invalid_argument`, `unavailable`,
  ...); `cancelled` stays silent. A refused `call_dtmf` echoes nothing and drops the digits queued behind it.
  No action reads a command's result; the screens follow the state stream. Open (ROADMAP D3-open): whether
  `not_found` from `call_answer`, `call_decline` and `call_hangup` for a call that has just ended stays silent.
- The incoming window's `TauriBackend` never starts the core: it calls `incoming_subscribe`, fills `incoming`
  from the newest message (a lower `rev` is dropped) with an empty `accountId`, and its only call commands
  are `call_answer` and `call_decline`; Rust shows and hides the panel.
- Calling back from history: `useCallTarget` passes the account of the entry to `placeCall` and never another
  one; the button is enabled while any account is registered and online, so an entry whose account is gone or
  not registered shows `account-unavailable` (title `error.account_unavailable.title`, body the keypad's
  account reason) instead of calling. `CallTarget.callable()` takes no account for that reason.
- Not in the existing types, so not shown yet: a pending hold or resume, `remoteHold`, `ending`, the transfer
  kind and stage, a transfer requested by the far end (`transferRequest`; there is no action for
  `call_transfer_request_accept` or `_reject`) and the line number. Real calls against lab Asterisk are
  manual checks. These items are tracked as ROADMAP D3-open.

Implementation notes (D3-screens):

- `Call` now carries `line`, `holdPending` (media `hold_pending` or `resume_pending`), `remoteHold`, `ending`,
  `transfer` (`kind`, `stage`) and `transferRequest` (`id`, `target`), copied from the wire by `CallMirror`; the
  phase mapping is unchanged. New actions `acceptTransferRequest` and `rejectTransferRequest` send
  `call_transfer_request_accept` and `_reject` with the request id. A peer that is a `sip:` or `sips:` URI is
  shown as its user part (`displayNumber`), or the host when there is none.
- Call command refusals: `cancelled` and `busy` stay silent, `invalid_argument` of `call_dial`,
  `call_transfer_blind` and `call_consult_start` becomes the error code `invalid-target`, which the error
  banner never shows; the dialer and the transfer sheet show it under their field and clear it on the next
  keystroke. Every other code is `command-failed` with the code as detail, and the banner names the reason
  for `refused`, `not_found` and `unavailable`. `not_found` for a call that has just ended is shown, as
  `refused` is (D3-open asked whether it should stay silent).
- Repeated clicks: an action button is off from the click until the state it changes moves (its call, phase or
  hold flag, the incoming list, the call count, the consultation, the DND flag), until `snapshot.error`
  changes, or for `GUARD_RELEASE_MS` (3 s), whichever comes first. Actions return nothing, so the screens
  cannot see a command end; the time limit is for commands that change nothing (`busy`, `cancelled`, an
  idempotent hold). Keypad digits are never guarded; the backend queues them.
- In-call keypad: digits go out only for a call that is `talking` and neither ending nor changing hold state;
  typed digits are ignored with a modifier key held, so the `⌘1` to `⌘4` shortcuts do not dial.
- Dial links: the main window takes `dialer_take_prefill` at start and after every `hail://dialer-prefill`
  event, but only while the dialer can be shown (not on the sign-in screens) and only with the Tauri backend.
  The dialer fills the number field with `target` and shows `display` for confirmation; nothing is dialled
  until the user presses Call. While a call is live the link stays pending and the route does not change;
  the dialer shows it when it opens, and the keypad opens by itself when the last call ends. Once the dialer
  has shown a link, leaving the keypad drops it, so an unused link never comes back after a later call.
  A link that cannot be taken shows a warning in the dialer.
- Incoming window: a stack of cards, each with its own answer and decline; "Hold and answer" is shown when the
  main window has a call or, in the incoming window, when the core marked the call `waiting`. The window never
  moves the keyboard focus. It does not close itself: Rust hides the panel when the list empties, and the
  cards disappear with the list. The window shows the error banner, since it has no other place for a refusal;
  a refusal is dropped once the list is empty (it may arrive before or after the list empties), so the next
  call never opens under a stale banner. While another card remains, the refusal stays visible.
- The call screen without a call (a route that outlives the call for a moment) shows an empty state with a
  link to the keypad. A transfer started from the sheet keeps the sheet open until the state moves, so a
  refused target can be shown in it. The consultation bar is shown whatever call has the focus; Complete is
  off until the consultation leg is talking.
- Known gaps: stream notices (`transfer_failed`, `call_ended`) are not handled yet, so a blind transfer that
  fails only shows as its progress line disappearing; the main window shows no call-waiting card for the
  Tauri backend (the panel does); line labels are 1-based (`line + 1`) on the assumption that the core's
  lines start at 0; real calls against lab Asterisk and the panel above other applications are manual checks.

Implementation notes (D2-screens):

- The sign-in screens read only `signIn`, `secretStore` and `session` of the snapshot and keep no copy of the
  automaton. The server domain on every screen is `signIn.domain` (the typed host while discovery runs, the
  host of the issuer afterwards); no text the server sends can replace it. The controls of a step are off while
  `signIn.busy` is true or the local deadline `retryAtMs` has not passed; the deadline is counted down once a
  second in the webview, and a `busy` that outlasts it keeps the controls off.
- `busy` and `refused` answers to a command never open the error banner; every other code does, as its code.
  A secret or code field is cleared when its answer is sent; text and choice values stay, so a wrong password
  keeps the user name. The typed values belong to one form, keyed by `stepId`, the field names and kinds, and
  the option values; a new step or new options start empty. When the controls turn back on, the keyboard
  returns to the field the server marked wrong, or else to the first field.
- The shell shows the sign-in screens while the session needs a sign-in or `signIn.step` is `provisioning`,
  whatever the route, except the settings and diagnostics routes.
- A `choice` field is drawn as radios up to four options and as a select above, from `options`, with `required`
  as `aria-required`. The answer carries only fields the user filled in.
- `secretStore.kind` `ephemeral` and `login-keychain` show a banner on the sign-in screens and in the main
  window; `system` and a missing store show none.
- `TauriBackend` now fills `user` from `session.server` (`name` and `email` empty) and the provisioning counts
  from the provisioned accounts, so the sign-out entry is reachable from a core session.

Implementation notes (I4c):

- `audio_session` carries the CallKit audio session state (`didActivate` is `active: true`, `didDeactivate` is
  `active: false`). `active` must be a boolean; a missing or other value does not parse (`invalid_argument`).
  The actor hands it to the engine when the request arrives, so changes reach the engine in the order the actor
  received them, and answers `null` once the engine thread has applied it. `HailCore::execute` runs each call
  on its own task, so two calls in flight at once have no order, and a change retried after a full queue (below)
  can land after a newer one: the app sends one `audio_session` change at a time and waits for its answer
  before it sends the next. On iOS the engine thread calls
  `audiosess_interrupt(!active)` of the `audiounit` module, which stops the audio units of the running calls on
  deactivation and starts them again on activation; with no call audio it does nothing. On other systems the
  command is accepted and does nothing. With no engine running (signed out, stopped or failed) there are no
  audio units to change, so the answer is also `null`. A full engine queue is tried up to 5 times in all,
  250 ms apart, and the answer is `busy` only when it stays full; any other engine error keeps its usual code.
  The engine keeps no session state: audio units a call creates after a deactivation start as usual, so the app
  sends `call_dial` and `call_answer` only while the session is active.
- `call_decline` takes an optional `busy` boolean (default `false`; `null` or another type does not parse).
  Without it an incoming call is declined with `603 Decline`, which also stops the call ringing on the user's
  other devices. With `busy: true` the client turns the reducer's `Reject 603` for that call into
  `Reject 486 Busy Here`, which ends only this device's branch of a forked call. The reducer's end reason is
  `LocalReject` in both cases; the history entry keeps the status the engine sent, so it reads `486` instead
  of `603`.

Implementation notes (I9, `app_lifecycle`):

- Without push, calls arrive while Hail is open; a call in progress continues in the background and on the lock
  screen. The iPhone app sends `background` when its scene goes to the background and `foreground` when it
  becomes active again; `inactive` sends nothing. From the tap on a dial until that dial is placed, refused or
  ended (the core has no call yet for most of that time) the app holds `background` back and sends it then. The
  core starts in `foreground`, or in `background` when `CoreSettings.start_in_background` is set: then the
  engine is paused before any account is added, so no line sends a REGISTER until `foreground` or a `push_wake`.
  A phase equal to the current one does nothing, so the app sends its last phase again whenever the core reaches
  `running`.
- The rule: a line is registered when the phase is `foreground`, or a call (any call not ended) runs on any
  line, or the line is in an open wake window (CORE-2 below). `background` with no call releases every other
  line: the engine sends REGISTER with `expires=0`, keeps the accounts and secrets, and sends no REGISTER for
  them until `foreground`: no retry, no check, no new or updated account, and a network change still rebuilds
  the transports but registers nothing. The release is the engine's global pause; a line in a wake window is
  turned on again on top of it with `set_registration`. The answer comes when no released line is registered or
  registering any more, when the phase changes again, or after 5 s, so the app holds a background task around
  it. With a call in progress the release waits until the last call has ended; `foreground` before that cancels
  it. That deferred release has no answer, so when the app sees the last call end while its phase is
  `background` and a line still shows `registered`, it holds a background task until no line outside a wake
  window shows `registered`, or for 5 s.
- `call_dial` needs a line that is registered or registering, so on a released line it answers `unavailable`:
  an outgoing call on it can start only after `foreground`, and one started from outside the app (Recents, Siri,
  CarPlay) while it is in the background is refused the same way. A line in a wake window is registered, so a
  call can be placed on it.
- `foreground` after a release takes the network-change path: the HTTP pool is reset, provisioning syncs at once
  and reopens its event stream, and the engine rebuilds its transports and registers every line again (while a
  call runs, the engine does that when the last call ends). It also closes every wake window, so no
  `wake_expired` follows. The wire state has no phase: a released line shows `registering`, then `registered`.

Implementation notes (CORE-2, `push_wake` and `push_register`):

- `push_wake { accountId, wakeId }`: each id is 1 to 128 bytes with no control characters, else
  `invalid_argument`. The account must be a provisioned line in the `edge` credential mode: an id the core does
  not know is `not_found`, a provisioned line in another mode or a manual account is `invalid_argument`. A
  `wakeId` among the last 16 the core accepted is answered `null` and does nothing. A second wake for the same
  line within 1 s of the last one is `busy`, and so is a wake that would open a 33rd window, or a 5th window
  waiting while the session is not restored (see below). Otherwise the answer is `null` as soon as the wake is
  recorded; the core does not wait for the REGISTER.
- A wake opens a window of 25 s for its line, one window per line; a later wake for a line with an open window
  moves its end to 25 s from then, keeps the latest `wakeId` and does nothing else. In `background` the core
  turns the line on with `set_registration(account, true)`; in `foreground` every line is registered already
  and the window only runs. The engine has no per-line network change (its `network_changed` rebuilds every
  transport), so the core does not call it for a woken line. The window runs on the monotonic uptime clock, so
  time the device spends asleep stretches it; the app ends its own handling of a wake by its own timer and does
  not wait for `wake_expired`. Releasing the lines while a window is open pauses every line and then switches
  the woken line back on, so that line unregisters and registers again once; an INVITE that arrives during that
  REGISTER round trip can be missed, a rare cost accepted for keeping the global pause as the release.
- Before the stored session is restored (restoring, unrestored, or signed in while provisioning has not synced
  yet and the line is not among the cached accounts), the wake is queued with its window running and is checked
  once the provisioned lines are applied: an edge line is turned on then, anything else is dropped without a
  notice. At most 4 such windows wait while the session is restoring or unrestored; a wake for a 5th line is
  `busy`. If the session does not come back before the window ends, the window ends without a notice. Windows
  of a session that ended or was replaced close without a notice and change no line of the next one; a wake
  that arrives while the next session restores starts a new waiting window. The core checks every open window
  again whenever the provisioned lines change: a window whose line is no longer an edge line or has left the
  profile (an account removed and created again comes back with a new id) closes without a notice, and in
  `background` with no call its line is released.
- When a window ends and no call started on its line since the latest wake, the core publishes
  `wake_expired { accountId, wakeId }` (the latest wake id) and, in `background` with no call on any line,
  releases the line with `set_registration(account, false)`. The notice is published in `foreground` too; only
  no line is released there. A call that starts on the line after the latest wake ends the window with that
  call instead: no notice, and when it was the last call in `background`, the deferred release above releases
  the line. Calls already up on the line when the latest wake arrived do not count, so a second wake during an
  earlier woken call keeps its own window after that call ends, and expires with a notice if no new call comes.
- `push_register { token, environment, hpkePublicKey, model?, osVersion? }`: `token` is exactly 64 lowercase
  hex characters, `environment` is `sandbox` or `production`, `hpkePublicKey` is an X25519 public key in
  base64url, `model` (at most 128 characters) and `osVersion` (at most 64) are optional strings with no control
  characters; anything else is `invalid_argument` before anything is kept. A well-formed registration is kept
  in memory only, for the life of the process (nothing is written to settings, the cache or diagnostics; the
  app sends it again on every launch), and answered `null` at once.
- The core then sends `PUT /api/v1/me/device` with `{ model, os_version, push: { handle:
  "apns:<environment>:<token>", hpke_public_key, hpke_suite: "x25519-sha256-chacha20poly1305" } }`. The
  server replaces all three fields with each PUT (an absent `model` or `os_version` clears it), so the body
  always carries what the app gave. It is sent only while all of these hold: the session is signed in and its
  restore has finished; the origin of the signed-in issuer is in `CoreSettings.direct_push_issuers` (scheme,
  host without case, port with the scheme's default); the cached profile has `push.enabled: true`; and the
  value differs from the last one the server accepted in this session. Otherwise no PUT is sent at all and the
  server keeps what it has. The core checks again on a `push_register` with a new value, when a restore
  finishes and when the profile changes (so `push.enabled` turning on sends the kept value). One PUT is in
  flight at a time.
- A network failure, `408`, `429` or a `5xx` other than `501` and `505` (also from the token refresh, or its
  `temporarily_unavailable` and `server_error` answers) is tried again 5 s, 30 s and 2 min later, then every
  10 min while the session lives. A `Retry-After` in seconds on such an answer delays the next attempt to the
  larger of the schedule step and the asked delay, the asked delay capped at 10 min. A `401` refreshes the
  token once and sends the PUT again, and a second `401` after that refresh counts as a refusal; a `401` while
  another request of the session is still in its rejected series (waiting for its own refresh to be accepted)
  refreshes nothing and is tried again on the schedule. Any other answer (`400`, `403`, `404`, `501`, `505`, or
  that second `401`) and any local failure (an answer too large, an insecure URL, no trust anchors, a token or
  body that cannot be encoded) is not tried again until the value changes or the session is restored again. A
  pending retry does nothing once the session or the value has changed. The log says only `push registration sent` or `push registration failed` with the
  HTTP status; the token, the key and the handle never appear in logs, errors or `Debug` output.

Not in stage 1 core, so no command yet (UI hides the control, no stub): noise reduction, auto gain, test tone,
level meter, per-account ring preference, favourites, updates. They come with D4, D5 and D8.

### Avatars

- The webview never sees a bearer token or a server URL for a picture. It holds the opaque token from `user`
  or a directory entry and asks `HailBackend.avatarUrl(userId, token)` for an image source; the result is
  `null` unless the id is a lowercase hyphenated UUID and the token matches `^[hg][0-9a-f]{16}$`. The Tauri
  backend answers `avatar://localhost/<userId>/<token>` (`http://avatar.localhost/...` on Windows); the mock
  backend answers a `data:` picture.
- Rust serves the scheme with `register_asynchronous_uri_scheme_protocol` to the main window only. It accepts
  a `GET` on host `localhost` or `avatar.localhost`, no port, no query and exactly the two segments
  `/<userId>/<token>`, both checked with the core's rules; anything else, a stopped core or a missing picture
  is `404` with an empty body, `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`. A picture is
  `200 image/jpeg` with `Cache-Control: private, no-store` and `nosniff`: the core keeps its own memory and
  disk cache, and the webview must not keep a picture the core has wiped at sign-out. No request header is
  reflected. The CSP `img-src` (release and dev) lists `avatar:` and `http://avatar.localhost`.
- The core fetch: `Client::avatar(userId, token)` (and `HailCore.avatar` in `hail-ffi`) returns the JPEG bytes
  or nothing. Without a valid token or id there is no request and no cache read. The URL is built only from
  the session's server origin as `/api/v1/users/<id>/avatar?v=<token>`; the bearer goes only to that origin,
  redirects are not followed, an answer other than `image/jpeg` with JPEG bytes of at most 256 KB is dropped
  and remembered as absent for 60 s, a `404` is absent for the server's `max-age`, `max-age` is honoured and a
  stale picture is revalidated with `If-None-Match`, and one request runs per `(userId, token)`; a caller
  that stops waiting does not stop the request for the others.
- Failures: a `5xx`, a transport error or a timeout keeps the stale picture of the same
  token, if there is one, for 60 s without another request; a picture of another token is never given in its
  place. A `401` refreshes the access token and asks once more with the new one; a second `401` counts as a
  failure (nothing for 60 s, no further retry). `429` pauses every picture request for `Retry-After` in whole
  seconds, 10 s when the header is absent or not a number (an HTTP date included), 300 s at most. An ETag that
  is longer than 128 bytes or holds anything but visible ASCII is ignored: the picture is kept without it
  and no `If-None-Match` is sent. `Cache-Control: no-store` gives the picture once and keeps it nowhere.
- Cache: 256 pictures in memory, and with a cache directory up to 20 MB on disk in `<cache>/avatars`, least
  recently used first out. The directory is `ClientConfig.cache_dir` (desktop: the app cache directory); on
  iOS it is `CoreSettings.cacheDir` in `hail-ffi`, an optional absolute path (a relative one is refused at
  start; the app passes its `Caches` directory). Without a cache directory pictures stay in memory only. A
  file is named by the hex SHA-256 of `origin|userId` and holds the origin hash, the token, the ETag, the
  store time, the max-age and the picture or an absent marker, closed by a SHA-256 digest. It is written to a
  temp file and renamed; a corrupt, foreign or unknown file is deleted. A directory removed while the app runs
  is made again by the next write. Sign-out, revocation and a stored session that is gone wipe memory and
  disk; the session-less state is reported only after the wipe. A new session drops the memory and drops the
  answers still in flight; on its first picture request the core deletes every file of another origin.
  Tokens and picture bytes are never logged.
- A wipe that cannot remove every file is remembered until a later wipe completes. Until then every disk read
  or write first tries to delete every file in `<cache>/avatars`, whatever its origin, and the core keeps
  pictures in memory only while that fails. The mark lives in the process: after a restart the next session's
  first scan deletes the files of other origins, while files of the same origin are read again.
- Links: `<cache>/avatars` must be a plain directory, checked with `lstat` before every scan, read, write and
  wipe; a symlink or any other kind of file there means memory only, and a wipe neither lists nor deletes
  through it. Cache files are opened with `O_NOFOLLOW` on Unix (on Windows a symlink check precedes the
  open), so a file swapped for a symlink is treated as corrupt and removed, never followed. The directory
  check and the later `chmod 0700`, listing and deletes are separate system calls, so a process with write
  access to the cache parent can still race them; such a process runs as the same user.

## 6. Window rights

- `capabilities/main.json`: every command above except `incoming_subscribe`, `diagnostics_set_trace` (stage
  3), `audio_session`, `app_lifecycle`, `push_wake` and `push_register` (iOS only); `core:event:allow-listen`
  stays only for `hail://dialer-prefill`.
- `capabilities/incoming.json`: `incoming_subscribe`, `call_answer`, `call_decline`, `window_hide_incoming`.
  Nothing else: no event listen, no window plugin, no dialog.
- Each command repeats the label check in Rust (`require`); `call_answer`/`call_decline` from I also check
  the phase. The test `the_incoming_window_may_only_dismiss_itself` becomes
  `the_incoming_window_may_only_answer_or_decline_a_ringing_call`: it asserts the four allowed commands, a
  refused `call_hangup` on an established call id, and refusal of every other command, `plugin:event|listen`,
  `plugin:dialog|save` and `plugin:fs|*`.
- Rust shows the incoming panel when the `incoming` list becomes non-empty and hides it when it empties; the
  webview no longer calls `window_show_incoming` (removed from `main.json`). The panel shows the first ringing
  call; a second ringing call is listed in the same panel (stage 1 has 2 lines).

## 7. Input and secrets

- No command takes a URL or a file path. Browser URLs come from the discovered `Server`; the export path comes
  from the native dialog in Rust; the iOS browser callback URL comes only through `hail-ffi`'s
  `browser_callback` as `Request::SigninBrowserCallback`; `navigation_allowed` stays.
- Args deserialize into structs with `deny_unknown_fields`; sizes are checked in the bridge before the
  request is built; the core validates content (MANUAL-ACCOUNTS.md, challenge `check_inputs`, call model).
- Challenge values and manual passwords deserialize into a `SecretText(Zeroizing<String>)` whose `Debug` prints
  `[redacted]`, are turned into `Secret` at once and are dropped when the request ends. They never enter
  `WireState`, notices, `report()` text, tracing fields or error strings. Known gap: the IPC body and its
  `serde_json::Value` are copies outside our control (like the Security.framework copies in ADR-6).
  On iOS the request string and the Swift `String` that holds it are such copies too.
- The Tauri `tracing` feature stays off (it would log command arguments).
- The webview clears secret inputs after every submit, whatever the result; mock backends follow the same rule.
- Secret store: desktop passes `SecretStoreChoice::from_env_in_debug_builds()`, or
  `from_env_preferring_login_keychain()` when built with the `preview-keychain` feature (RELEASE.md section 9:
  the login keychain unless `HAIL_SECRET_STORE` says otherwise, `backend` `login_keychain`, no `reason`);
  `hail-cli` passes `--secret-store` or `HAIL_SECRET_STORE`. The backend is in `secretStore` from the first
  snapshot.
- Sign-in state lives in the client actor, not in Tauri state; the bridge holds `Arc<Client>` and no lock across
  an await. A second sign-in request while one runs is `busy` (the UI also disables the control).

## 8. Diagnostics (D7)

- Stats: `CallStatsWire` mirrors `diagnostics::CallStats` plus `localAddress` and `remoteAddress`; every field
  is `null` when not reported. The engine reports nothing today, so `diagnostics.stats` stays empty until C18
  adds RTCP and jitter-buffer figures at 1 Hz. Until then D7 shows "not reported" per field. D7's acceptance:
  the screen renders reported values within a second of their arrival and "not reported" otherwise (checked
  with a fake engine). "Live stats update every second against lab Asterisk" moves to C18.
- SIP trace: `trace` is always off in stage 1. In stage 3, with C18, it is switched on from the UI after an
  in-app confirmation that names what is written (SIP messages including numbers, secrets removed, 24 h); the
  screen shows the time left from `expiresAtMs` and a switch to turn it off. `SipTrace::record` has no caller
  yet: C18 adds the engine tap.
- Export command: `diagnostics_export` is a desktop command of its own, not a `routes!` entry. It checks the
  window and that the arguments are empty, refuses with `busy` while another export (dialog included) runs,
  answers `unavailable` before `core_start` without opening a dialog, then shows the save dialog on a blocking
  thread (`blocking_save_file`, parent: the main window). A closed dialog is `cancelled`; a location that is
  not a file path is `failed`. Default name `hail-diagnostics-YYYYMMDD-HHMMSS.tar` in UTC, filter `.tar`.
- Export path: the chosen path goes to the client as `Request::DiagnosticsExportTo`, a variant that never
  deserializes, so no caller (webview or `hail-cli` stdin) can name a path. The client runs
  `Diagnostics::export_bundle` on its own task with the desktop version as the bundle's `app_version`. The core
  refuses relative paths, `..`, non-`.tar` names and a missing parent, and creates the file with `create_new`
  and mode `0600`: an existing file or a symlink at the name is `already_exists` and the UI asks for another
  name; nothing is overwritten or deleted. A relative path, `..` or a name without `.tar` is
  `invalid_argument`; a missing parent and every other failure `failed`.
- Dialog plugin: `tauri-plugin-dialog` (MIT OR Apache-2.0, allowed by `deny.toml`) is registered for its Rust
  API only, with no dialog or fs permission in any capability; `tauri-plugin-fs` is linked through it but never
  registered. The plugin injects a script that routes `window.alert` and `window.confirm` to
  `plugin:dialog|message`, which no capability grants, so the webview must not use them.
- The webview gets the file name, size and truncation flag, never the full path, and never gets log text or
  SIP messages, redacted or not; only figures, statuses and the summary.
- TS: `DiagnosticsState.reported` (per call id, nullable figures), `exportStatus` (`idle`, `running`,
  `saved`, `already-exists`, `failed`; `cancelled` and `busy` return to `idle`) and `lastExport`
  (`{ fileName, bytes, logsTruncated }`, cleared when a new export starts).
- Open before the D7 screen: the wire carries no app version, build or registrations, so
  `DiagnosticsState.registrations` stays empty in `TauriBackend`. Either the wire grows (for example
  `diagnostics.app { version, build }`) or the screen takes the version from `UpdateState` and registrations
  from `accounts` without `renewsInMinutes`, which has no source. To be decided by the architect.

## 9. `hail-cli` (C12)

Status: implemented in `crates/hail-cli` (C12, 2026-12-08); usage and examples are in [`docs/CLI.md`](../CLI.md).
Decided while implementing: a line is at most 64 KiB; a request runs on its own task, so a second request while
one runs follows the actor's rules (`busy` for a sign-in step); a notice is a separate message (the only kind the
client emits is `wake_expired`, section 4); the CLI uses `Transport::Tls`; `--allow-loopback-http` on `run` and `discover`
switches to `Transport::TlsOrLoopbackHttp` (plain HTTP for loopback hosts only) and logs a warning. It is meant for
tests and CI against a local server; a password then crosses loopback in clear; a closed stdout (broken pipe)
is a clean stop (exit 0), any other stdout write error is exit 1.

- One process model: `hail-cli run [--data-dir D] [--secret-store ...] [--audio platform|files:DIR]
  [--sip-ca FILE]... [--allow-loopback-http]`. Requests come as JSON lines on stdin
  `{ "id": "7", "cmd": "call_dial", "args": { ... } }` with the same names and args as section 5 (window rules
  do not apply); stdout carries JSON lines: the same `snapshot`/`slice`/`notice` messages and
  `{ "type": "result", "id": "7", "ok": true, "value": ... }` or `{ ..., "ok": false, "error": "refused" }`.
  Logs go to stderr through the redacting writer. EOF or `{ "cmd": "shutdown" }` stops cleanly.
- Engine settings come only from the command line or the environment (`HAIL_AUDIO`, `HAIL_SIP_CA`; a flag wins
  over its variable), never from a stdin request; no request names a path. `files:DIR` uses `DIR/source.wav` (must
  exist) and writes `DIR/sink.wav`. `--sip-ca` replaces the system roots for SIP TLS; the server is always verified.
- One-shot subcommands only where no session is needed: `hail-cli discover <address>` (methods JSON),
  `hail-cli version`. No daemon, no socket.
- Secrets between runs: whatever `open_secret_store` gives. Linux CI is `ephemeral` or `memory`, so each `run`
  signs in through stdin; with `login-keychain` on a Mac `run` restores the session at start. Passwords never on
  argv. No file store.
- Exit codes: 0 clean stop; 1 runtime failure (core or engine stopped); 2 usage; 3 discovery failed (not found,
  invalid answer, redirect refused; the `min_client_version` check is not done yet, an unusable method is
  `kind: unsupported` with exit 0); 4 network or TLS failure. Request failures are JSON results, not exit codes.
- Accounts: provisioned and manual (C8 is in main), same requests as the desktop.

## 10. Slices

| Id | Scope | Depends | Agent | Risk |
|---|---|---|---|---|
| C14 | `hail-client`: crate, `Client::start`, secret store, engine adapters (`AccountEngine`, `AudioRouteSink`), actor, `WireState` (core, secretStore, session from restore, accounts, audio), stream with rev and resync, `Request` dispatch skeleton, wire fixtures | C2, C4, C7, C8, C9 | coder-opus xhigh | C, S |
| C15 | Sign-in orchestration in the actor: discover, methods, challenge, browser, back/cancel/restart, skip, sign-out, revoked, provisioning start and `follow` | C14, C6 | coder-opus xhigh | S, C |
| C16 | Call executor: call model driver, engine replies, EventsSkipped reconcile, DND, transfers, history record on `CallEnded` (drops the record of an issuer whose session has ended, HISTORY.md gap), mute flag | C14, C5, C10, C17 | coder-opus xhigh | C |
| C17 | `hail-sip`: per-call mute (audio source mute on the engine thread) | C4 | coder-opus xhigh | N, C |
| C18 | `hail-sip`: RTCP and jitter stats at 1 Hz as an engine event; SIP message tap into `SipTrace::record` | C4, C11 | coder-opus xhigh | N, C |
| D9 | Desktop bridge base: `Client` in Tauri state, `core_*` on it, `state_subscribe` channel, error codes, capabilities, ACL tests; TS `contract.ts` parsers and `TauriBackend` state mapping | C14 | coder-opus xhigh | S |
| D2 | Sign-in commands with `SecretText`, TS actions, domain on every sign-in screen, both banners, `choice` field | D9, C15 | coder-opus (bridge), coder-pro (screens) | S |
| D3 | Call and DTMF/transfer/mute commands, incoming channel and rights, Rust-driven panel; TS actions and screens | D9, C16 | coder-opus (bridge), coder-pro (screens) | S, C |
| D7 | Diagnostics commands, dialog export; screen on nullable stats (trace switch: stage 3, with C18) | D9, C11 | coder-opus (bridge), coder-pro (screen) | S |
| C12 | `hail-cli run` over `Client::execute`, JSON lines, exit codes | C14, C15, C16 | coder-pro | — |

Order: C14 ∥ C17 ∥ C18 → C15 ∥ D9 → C16 → D2, D3, D7 bridge parts (parallel, different command files) → their
screens and C12 (parallel).

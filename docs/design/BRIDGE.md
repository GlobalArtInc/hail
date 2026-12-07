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
- **Errors:** bare snake_case strings (existing contract extended): `failed`, `stopping`, `invalid_argument`,
  `forbidden`, `busy` (a sign-in step or export is already running), `not_found` (unknown or stale id),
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
signIn: { step: "address"|"resolving"|"methods"|"challenge"|"browser"|"provisioning"|"failed",
          address: string, domain: string|null, organisation: string|null,
          methods: [{ id, label, kind: "challenge"|"browser"|"unsupported" }],
          challenge: { stepId, message: string|null, error: { code, message }|null,
                       fields: [{ name, label, kind: "text"|"secret"|"otp"|"choice", required,
                                  options: [{ value, label }]|null }] }|null,
          failure: "not_found"|"tls"|"offline"|"needs_update"|"unavailable"|"rejected"|null,
          requiredVersion: string|null, busy: boolean }
accounts: [{ id, kind: "provisioned"|"manual", label, address, authUser: string|null, locked: boolean,
             status: "registered"|"registering"|"failed"|"waiting_network"|"off_by_policy",
             manual: ManualDetails|null }]       // no password, ever
manualPolicy: "allow"|"deny"|"allow_domains"
calls: [{ id, line, accountId, direction, peer, displayName: string|null, phase, media, remoteHold,
          muted, ending, startedAtMs, answeredAtMs: number|null,
          transfer: { kind: "none"|"blind"|"consulting"|"attended", stage: string|null, consultId: string|null },
          consultFor: string|null, transferRequest: { id, target }|null }]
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

## 4. Stream messages, order, resync

```
{ type: "snapshot", rev, state: WireState }
{ type: "slice", rev, slice: "core"|"secretStore"|"session"|"signIn"|"accounts"|"calls"|"audio"|"diagnostics"|"history"|..., value }
{ type: "notice", rev, notice: { kind: "incoming_refused"|"call_ended"|"transfer_completed"|"transfer_failed"
                                       |"command_failed"|"transfer_requested", ... } }
{ type: "incoming", rev, calls: [{ callId, name: string|null, number, accountLabel, waiting }] }  // incoming channel only
```

- A slice replaces that part of the state whole (calls ≤ 8, accounts ≤ 32 + provisioned, devices ≤ 256), so no
  deltas and no merge rules. Stats slices are sent at most once a second.
- `rev` is strictly increasing within one `Client`. The UI keeps the last `rev`; a message with `rev ≤ last` is
  dropped; a gap (`rev > last + 1`) makes it call `state_subscribe` again, which starts with a fresh snapshot.
- `CoreEvent::EventsSkipped` and `EngineEvent::EventsSkipped` inside the client: take an engine snapshot, feed
  `Terminated` for calls that no longer exist (CALL-MODEL.md), recompute every slice and send one `snapshot`.
- A notice is fire-and-forget; missing one never needs a resync.

## 5. Requests

All ids are strings (call ids decimal). Windows: M = main, I = incoming. Result `null` unless stated.

| Command | Args | Result | Windows | Notes |
|---|---|---|---|---|
| `core_start`, `core_status` | — | status | M | existing |
| `state_subscribe` | channel | null | M | snapshot first |
| `signin_discover` | `{ address }` | null | M | ≤ 512 bytes; `busy` while a step runs; outcome in `signIn` |
| `signin_choose_method` | `{ methodId }` | null | M | browser flow: the core builds the URL from the discovered `Server` and opens it with `SystemBrowser` |
| `signin_answer` | `{ stepId, values: { [name]: string } }` | null | M | names must be the current step's fields; ≤ 16 values, ≤ 1024 bytes each |
| `signin_back`, `signin_cancel`, `signin_restart` | — | null | M | cancel ends challenge or browser wait and resolves a pending request with `cancelled` |
| `signin_skip` | — | null | M | personal-only mode |
| `session_sign_out`, `session_ack_revoked` | — | null | M | |
| `accounts_retry` | — | null | M | provisioning and manual `sync_now`; while the stored session is restoring or unrestored it restarts the restore instead (see below) |
| `manual_create` | `ManualInput` | `{ id }` | M | password required |
| `manual_update` | `{ id, input: ManualInput }` | null | M | password optional (kept when absent) |
| `manual_delete` | `{ id }` | null | M | |
| `call_dial` | `{ accountId, target }` | `{ callId }` | M | target ≤ 256 bytes, no control chars; client turns digits into a URI on the account's domain, `sip:`/`tel:` through the D6 parser |
| `call_answer`, `call_decline` | `{ callId }` | null | M, I | I: only a call in phase `incoming`, else `not_found`; for a call that left that phase after the bridge check, the actor answers as in the C16 notes below |
| `call_hangup`, `call_hold`, `call_resume` | `{ callId }` | null | M | |
| `call_set_mute` | `{ callId, muted }` | null | M | executor state + engine command (C17), not the reducer |
| `call_dtmf` | `{ callId, digits }` | null | M | `[0-9*#A-D]`, ≤ `MAX_DTMF_DIGITS` |
| `call_transfer_blind` | `{ callId, target }` | null | M | |
| `call_consult_start` | `{ callId, accountId, target }` | `{ callId }` | M | |
| `call_transfer_complete`, `call_consult_cancel` | `{ callId }` | null | M | |
| `call_transfer_request_accept`, `..._reject` | `{ transferId }` | null | M | |
| `call_set_dnd` | `{ enabled }` | null | M | |
| `audio_select` | `{ role: "capture"|"playback"|"ring", device: "default"|id }` | null | M | id must be in the current list |
| `diagnostics_set_trace` | `{ enabled }` | null | M | UI confirms before enabling |
| `diagnostics_export` | — | `{ fileName, bytes, logsTruncated }` | M | Rust opens the save dialog; `cancelled`, `already_exists` |
| `history_page` | `{ cursor?, search? }` | `{ entries, nextCursor }` | M | HISTORY.md limits |
| `history_delete` | `{ id }` | null | M | |
| `history_clear`, `history_mark_seen` | — | null | M | seen mark is a plain setting |
| `directory_search` | `{ text, cursor?, limit? }` | `{ status: "ok", entries, nextCursor } \| { status: "rate_limited"\|"unavailable", retryAfterSecs } \| { status: "superseded" }` | M | |
| `dialer_take_prefill` | — | prefill or null | M | D6, unchanged |
| `incoming_subscribe` | channel | null | I | `incoming` messages only |
| `window_hide_incoming` | — | null | M, I | existing |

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
- An unknown `HAIL_SECRET_STORE` in a debug build fails `core_start` (`failed`); release builds ignore the
  variable.
- Lossy mappings in `TauriBackend` until the screens learn the wire values: account `registering` shows as
  `waiting-network`, a `choice` field as `text`, the sign-in failure `rejected` as `notfound`.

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
  browser wait that times out or a browser that does not open `unavailable`. A wrong password stays on the
  step with the server's `error`; a network failure keeps the step with `failure` `offline` or `tls`.
- A step answered with `temporarily_unavailable` keeps the step with `failure: "unavailable"` and
  `busy: true` until the server's `Retry-After` (10 seconds without one, at most 5 minutes) has passed; as
  for a running step, `signin_discover`, `signin_choose_method` and `signin_answer` before that are `busy`,
  while back, cancel, restart and skip leave the step. The wire carries no time left.
- The browser URL is built by C6 from the discovered server; the client opens it only when it is on the
  issuer's origin over `https` (or `http` on a loopback host). It never reaches the state.
- After a sign-in `signIn.step` is `provisioning` until the provisioning status leaves `Starting`; the session
  is `signed_in` from the start of that step. The request resolves after `session.issuer` is written; when it
  cannot be written the request is `failed` and the new session is signed out as by `session_sign_out`.
- `session_sign_out` runs after the manual requests queued before it, wipes through `Provisioning::sign_out`
  and removes `session.issuer`; the session then is `personal_only`. When the refresh token cannot be deleted
  the request is `failed`, `session.issuer` stays and the session is unrestored, so another sign-out deletes
  it. With an unrestored stored session, or when the provisioning of the session has already stopped, the
  client wipes the issuer's data on this device without the server (`wipe_without_session`, see
  PROVISIONING.md), then deletes the stored refresh token and the setting; the server is not told. When a part
  of that fails the request is `failed`, the setting stays and the session is unrestored. A stored session
  whose refresh token is missing is wiped the same way when it is restored (at start or by `accounts_retry`)
  and its setting removed; the session then is `none`. A revoked session stays `signed_in` with `revoked: true`
  (its stored issuer is removed at once) until `session_ack_revoked` or `session_sign_out` makes it
  `personal_only`. `signin_skip` makes it `personal_only` too; it is not stored.

Implementation notes (C16):

- Call commands go through the C5 reducer in the actor; while the engine is not running every call command is
  `unavailable`. Call and transfer ids are decimal without leading zeros: text that is not 1 to 20 ASCII digits
  is `invalid_argument`, an id the model does not know is `not_found`. Reducer refusals: `UnknownCall` and
  `UnknownTransfer` are `not_found`, `EmptyTarget` and `InvalidDigits` `invalid_argument`, the rest `refused`.
- Targets of `call_dial`, `call_consult_start` and `call_transfer_blind`: at most 256 bytes, no control
  characters, white space at both ends trimmed. With a `sip:`, `sips:`, `tel:` or `callto:` scheme the text
  goes through `hail_core::uri::parse`; without one it must be a number (digits, `*`, a leading `+`, the
  separators ` -.()`, at most 32 symbols). A number becomes `sip:<number>@<host of the account address>`. What
  the engine cannot carry is `invalid_argument`: `#` in a number (also as `%23` in a `tel:` or `callto:`
  link), URI parameters or headers, a SIP URI without a user part. After parsing, the number and the user part
  of a `sip:` or `sips:` target must be 1 to 64 bytes of ASCII letters, digits and `-_.!~*'()+`; anything else
  the parser accepts (`&`, `=`, `$`, `,`, escapes) is `invalid_argument`. An unknown `accountId` is `not_found`; an account without an engine line, or whose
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
  another session). A second end of the same call records nothing.
- Open: a session the server revokes is wiped inside `hail_core::provisioning` before the client sees
  `Revoked`, so a record queued in that window can still land after the wipe. Closing it needs a signal or a
  guarded record from the core.
- The incoming window's list is derived by the bridge from `calls` in phase `incoming` that are not ending:
  `callId`, `name` (display name), `number` (peer), `accountLabel` (label of the call's account) and `waiting`
  (another call exists, as in CALL-MODEL.md). Answer and decline from that window are still checked against
  the bridge's list; in the actor they go through the reducer. `call_decline` is `refused` for a call that has
  left phase `incoming`. `call_answer` is idempotent while the call is answering and not ending (success, no
  second engine command) and `refused` once it is established or ending. A call that has ended is
  `not_found` for both.
- Not yet: stream notices, and calls that are live when the app exits (the actor stops before the engine, so
  they are not recorded).

Not in stage 1 core, so no command yet (UI hides the control, no stub): noise reduction, auto gain, test tone,
level meter, per-account ring preference, favourites, updates. They come with D4, D5 and D8.

## 6. Window rights

- `capabilities/main.json`: every command above except `incoming_subscribe`; `core:event:allow-listen` stays
  only for `hail://dialer-prefill`.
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
  from the native dialog in Rust; `navigation_allowed` stays.
- Args deserialize into structs with `deny_unknown_fields`; sizes are checked in the bridge before the
  request is built; the core validates content (MANUAL-ACCOUNTS.md, challenge `check_inputs`, call model).
- Challenge values and manual passwords deserialize into a `SecretText(Zeroizing<String>)` whose `Debug` prints
  `[redacted]`, are turned into `Secret` at once and are dropped when the request ends. They never enter
  `WireState`, notices, `report()` text, tracing fields or error strings. Known gap: the IPC body and its
  `serde_json::Value` are copies outside our control (like the Security.framework copies in ADR-6).
- The Tauri `tracing` feature stays off (it would log command arguments).
- The webview clears secret inputs after every submit, whatever the result; mock backends follow the same rule.
- Secret store: desktop passes `SecretStoreChoice::from_env_in_debug_builds()`; `hail-cli` passes
  `--secret-store` or `HAIL_SECRET_STORE`. The backend is in `secretStore` from the first snapshot.
- Sign-in state lives in the client actor, not in Tauri state; the bridge holds `Arc<Client>` and no lock across
  an await. A second sign-in request while one runs is `busy` (the UI also disables the control).

## 8. Diagnostics (D7)

- Stats: `CallStatsWire` mirrors `diagnostics::CallStats` (all fields nullable) plus media addresses. The engine
  reports nothing today; C18 adds RTCP and jitter-buffer figures at 1 Hz. Until then D7 shows "not reported"
  per field. D7's acceptance: the screen renders reported values within a second of their arrival and "not
  reported" otherwise (checked with a fake engine). "Live stats update every second against lab Asterisk"
  moves to C18.
- SIP trace: on from the UI after a confirmation that names what is written (SIP messages including numbers,
  secrets removed, 24 h); the screen shows the time left from `expiresAtMs` and a switch to turn it off.
  `SipTrace::record` has no caller yet: C18 adds the engine tap.
- Export: `tauri-plugin-dialog` (MIT OR Apache-2.0, allowed by `deny.toml`) used from Rust only, no dialog or
  fs permission in any capability. Default name `hail-diagnostics-YYYYMMDD-HHMMSS.tar`, filter `.tar`. The path
  goes to `Diagnostics::export_bundle`, which already refuses relative paths, `..`, non-`.tar` names and a
  missing parent, and creates with `create_new` (an existing file or a symlink at the name is refused):
  answer `already_exists`, the UI asks for another name; nothing is overwritten or deleted. The webview gets
  the file name, size and truncation flag, never the full path.
- The webview never gets log text or SIP messages, redacted or not; only figures, statuses and the summary.

## 9. `hail-cli` (C12)

- One process model: `hail-cli run [--data-dir D] [--secret-store auto|login-keychain|memory]`. Requests come
  as JSON lines on stdin `{ "id": "7", "cmd": "call_dial", "args": { ... } }` with the same names and args as
  section 5 (window rules do not apply); stdout carries JSON lines: the same `snapshot`/`slice`/`notice`
  messages and `{ "type": "result", "id": "7", "ok": true, "value": ... }` or `{ ..., "ok": false,
  "error": "refused" }`. Logs go to stderr through the redacting writer. EOF or `{ "cmd": "shutdown" }` stops
  cleanly.
- One-shot subcommands only where no session is needed: `hail-cli discover <address>` (methods JSON),
  `hail-cli version`. No daemon, no socket.
- Secrets between runs: whatever `open_secret_store` gives. Linux CI is `ephemeral` or `memory`, so each `run`
  signs in through stdin; with `login-keychain` on a Mac `run` restores the session at start. Passwords never on
  argv. No file store.
- Exit codes: 0 clean stop; 1 runtime failure (core or engine stopped); 2 usage; 3 discovery failed (not found,
  needs a newer version); 4 network or TLS failure. Request failures are JSON results, not exit codes.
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
| D7 | Diagnostics commands, dialog export, trace switch with confirmation; screen on nullable stats | D9, C11 | coder-opus (bridge), coder-pro (screen) | S |
| C12 | `hail-cli run` over `Client::execute`, JSON lines, exit codes | C14, C15, C16 | coder-pro | — |

Order: C14 ∥ C17 ∥ C18 → C15 ∥ D9 → C16 → D2, D3, D7 bridge parts (parallel, different command files) → their
screens and C12 (parallel).

# HailKit

Swift packages of the Hail iPhone app.

## HailModel

The Swift mirror of the client contract (`docs/design/BRIDGE.md`, sections 3 to 5) and the state `Store`.

### Store

- Rev rules (BRIDGE section 4, as in the desktop backend): every stream message carries `rev`, snapshots,
  slices and notices alike. After each subscribe the last rev is unknown and the first snapshot is taken
  whatever its rev. After that a message with `rev <= lastRev` is dropped, a snapshot with a higher rev
  replaces the state, and a slice or notice must carry `lastRev + 1`. Any other slice or notice is a gap: the
  Store subscribes once more and drops every slice and notice until the fresh snapshot arrives. An accepted
  notice moves `lastRev` and goes to every open notice stream.

  | State | snapshot | slice or notice at `lastRev + 1` | message with `rev <= lastRev` | any other slice or notice |
  | --- | --- | --- | --- | --- |
  | rev unknown (after a subscribe) | `applied` | `gap` | not checked | `gap` |
  | rev known | `applied` | `applied`, `ignoredUnknownSlice` or `noticeDelivered` | `droppedStale` | `gap` |
  | awaiting a snapshot (after a gap) | `applied`, whatever its rev | `droppedAwaitingSnapshot` | `droppedAwaitingSnapshot` | `droppedAwaitingSnapshot` |

- A stream message that does not decode sets `failure` to `invalidResponse` and resubscribes once, even before
  the first snapshot. A second one before the fresh snapshot halts the stream.
- `start()` while a start is running or the stream is live returns at once, so overlapping calls subscribe
  once. Such a call returns before the first one has finished and even if it later fails: read `failure` or
  `state` rather than take a returned `start()` as a live stream. When the stream ends, halts or a
  resubscribe fails, `failure` says why and `start()` may be called again.
- The Store calls `backend.start()` once per backend session: a `start()` after the stream ended only
  subscribes again. `stop()` always calls `backend.shutdown()`, and the next `start()` starts the backend
  anew. To restart a backend that failed, call `stop()` and then `start()`.
- `start()` and `stop()` reach the backend one after another, in call order: `backend.start()`,
  `backend.subscribe()` and `backend.shutdown()` never overlap each other. `stop()` during `start()` makes
  that `start()` throw `cancelled`; `stop()` returns after the backend's `start()` has finished and
  `shutdown()` has run, so a cancelled start never leaves the backend running. A `start()` during `stop()`
  waits for the shutdown. A resubscribe after a gap runs outside this order and may meet a `shutdown()`.
- When `stop()` wins a race with a subscribe, the Store drops the stream that `subscribe()` returned without
  a release call; a backend with per-subscriber state frees it in `shutdown()`.
- Notices: each `makeNotices()` call returns a new stream that gets every notice accepted from then on (up to
  the newest 64 unread). A stream ends when its consumer is cancelled or when the Store is released; a
  cancelled consumer does not affect the others, so a new consumer calls `makeNotices()` again. Streams
  outlive `stop()` and a later `start()`. Call `makeNotices()` before `start()` to see every notice: a
  notice accepted while no stream is open is dropped. A notice stream does not hold the Store.
- States: each `makeStates()` call returns a new stream that starts with the current state, if there is
  one, and then gets every state the Store takes (each snapshot and each applied slice) in order, one element
  per message. Observing `state` instead may merge several slices that the pump applies in one main-actor
  turn into one change; a consumer that must see every transition, such as the CallKit adapter, reads this
  stream. Its buffer is unbounded, so a consumer keeps reading or cancels. A state stream ends and is
  forgotten like a notice stream and does not hold the Store either.
- The Store does not keep itself alive: a Store that is dropped without `stop()` is released and its pump is
  cancelled. It does not call `shutdown()` on the backend then; that stays the owner's job.

### CoreBackend lifecycle

What the Store promises a backend and what a backend over the real core (the app's `RustBackend`) provides.
`MockBackend` is a test double and only follows the call order.

- `start()` is called once per backend session: once before the first `subscribe()`, and again only after
  `shutdown()` has returned. A `start()` while a session is live fails with `refused`; it never crashes.
- `start()` is bounded: it returns or throws within a fixed limit even when the core hangs, so it never
  blocks the Store's serial lifecycle. A start that missed the limit, or whose caller was cancelled, throws
  (`unavailable` or `cancelled`) and the backend shuts the late core down by itself when it arrives.
- `shutdown()` comes after `start()` has returned or thrown, never during it (the Store orders them). It is
  idempotent and returns when the running core, and any core abandoned by a start that timed out or was
  cancelled, has stopped, so the next `start()` can claim the core again. It ends every stream that
  `subscribe()` returned.
- Both waits for a stopping core are bounded by the same limit. A `shutdown()` that gives up logs it and
  returns; the next `start()` waits for that core within the limit first and throws `unavailable` if it has
  still not stopped, without starting a second core. So `start()` takes at most twice the limit.
- One live subscription per client: a new `subscribe()` replaces the previous one, whose stream ends. Each
  stream starts with a snapshot. `subscribe()` and `execute()` before `start()` or after `shutdown()`
  fail with `unavailable` or `stopping`.
- `execute()` sends `{ "cmd", "args" }` only, at most 64 KiB; a larger or unencodable request fails with
  `invalid_argument` without reaching the core.

### JSONValue

- A JSON number decodes to `.number` while a `Double` holds it exactly, and to `.integer` or `.unsigned`
  beyond 2^53 (a `u64` such as a saturated `duration_ms`). Equality is by case, so in tests build large
  values with `JSONValue.int(_:)` or decode them, rather than write `.number` literals.

## HailCallFlow

The CallKit logic of the iPhone app without CallKit: `CallCoordinator` decides what goes to the core and what
goes to CallKit, and the CallKit adapter (slice I4b) only translates. Nothing in this module imports CallKit or
AVFoundation, so every rule runs under `swift test` on the Mac.

### What it owns and what it does not

- It owns the map between CallKit call UUIDs and core `callId`s, and whether the audio session is active. This
  is a mapping, not a copy of the core state: the calls themselves, their phase, hold and mute live in
  `WireState.calls` and reach the coordinator as a `CallSnapshot` (`CallSnapshot(state)` reads the calls, the
  account labels, DND and the server's dev mode).
- It does not own the CallKit objects, the audio session or the `Store`. I4b implements the two ports:
  `CommandSink` sends a `CoreCommand` to the core and later calls `commandCompleted(_:outcome:)` with the same
  `CommandID`; `CallKitReporter` turns reports into `CXProvider` and `CXCallController` calls and resolves the
  `CXAction` whose `uuid` is the action id it was given.
- The sink must deliver commands to the core in the order `send` was called, which is the order of increasing
  `CommandID`: each command reaches the core only after the one before it. The ordering rules below depend on
  it (`audio_session {active: true}` before a `call_dial` or `call_answer` after reactivation, `call_hangup` of
  the first call before `call_answer` of the second in end-and-accept). A sink that starts a separate `Task`
  per command breaks this; it has to queue commands and submit them one at a time. Answers may come back in
  any order.
- `OrderedCommandSink` is that sink: one consumer task on the main actor takes the commands from an
  `AsyncStream` in `send` order and awaits each one before it starts the next, then hands its outcome to the
  closure given to `connect(_:)` (outcomes that arrive before `connect` wait for it). It sends
  `audio_session {active}` as `Request.audioSession(active:)`. A command that cannot be queued any more fails
  with `unavailable`. It relies on the core answering every request and sets no timeout per command, so a
  request that never returned would hold every later command, `call_hangup` included.
- Inputs: `stateChanged(_:)` on every change of the Store state, `perform(_:)` for each CallKit action
  (`start`, `answer`, `end`, `hold`, `mute`, `dtmf`), `audioSessionActivated()` and `audioSessionDeactivated()`,
  `commandCompleted(_:outcome:)`, `callKitRejected(_:)` when CallKit refuses a reported or requested call, and
  `reset()` for `providerDidReset`.
- `takeStartOutcomes()` hands the adapter, once per call, how each start action of a call the app placed
  ended: `placed` when the dial answer names the call, `failed` with the reason (a refused or malformed dial
  answer, a third call, a CallKit refusal), or `ended` (an end action or a provider reset before the dial was
  answered).
- `StartWaits` keeps the adapter's dials until their outcome: one dial at a time (`begin` refuses a second
  while one is open), the outcome is kept when it comes before the wait and resumes the wait exactly once
  otherwise, and a dial with no outcome after `limit` (20 s) settles as `timedOut` and calls `expired`, after
  which a late outcome changes nothing. The sleep is injected, so the tests drive the limit by hand.
- `lastFailure` holds the last thing that went wrong (an action on an unknown call, a refused command), for the
  adapter's log. It names commands and error codes only, never targets or digits.

### Isolation

`CallCoordinator` is a `@MainActor` final class with synchronous methods, not an actor. The `CXProviderDelegate`
runs on the main queue and conforms on the main actor (`@MainActor CXProviderDelegate`, whose Objective-C
entry points check that they run on the main actor, as `MainActor.assumeIsolated` would), and the `Store` is
`@MainActor` too, so every input arrives on one executor in the order it happened. An actor would turn each
delegate call into a hop whose order against `didActivate` and the state stream is no longer the order CallKit
used, and an action could not be resolved before the delegate method returns. The ports are `@MainActor` and
must not call back into the coordinator synchronously: command answers come later, from the task that awaited
the core. The coordinator holds both ports strongly; it lives as long as the adapter that owns it.

### Ordering rules

- `call_dial` and `call_answer` are sent only while the audio session is active (rule X1 of the spike, carried
  to N calls). With an inactive session the start or answer action is fulfilled at once, because CallKit
  activates the session only after that, and the command goes out on `didActivate`. With an active session
  (a second call, a consultation call) the command goes out at once and the action is fulfilled or failed by
  the core's answer.
- So a core refusal fails the start action (`action.fail`) only when the session was already active. On the
  first call, the usual path, the action is already fulfilled when the dial goes out, and a refusal ends the
  call with `failed` instead. That CallKit activates the session only after the start action is fulfilled is
  rule X1 of the spike and is not yet confirmed on a device; if the device run shows otherwise, this rule
  changes.
- `reportOutgoingCallStartedConnecting` goes out when the start action is handled, before the action is
  fulfilled and before the dial, in every path (inactive session, active session, consultation call).
  `reportOutgoingCallConnected` goes out when the call reaches `established`.
- Answer and activation in either order give exactly one `call_answer`, after both.
- `didDeactivate` while a call has a path to the core sends `audio_session {active: false}`; the next
  `didActivate` sends `audio_session {active: true}` before anything else and dials nothing again. The flag
  survives the end of the call, so the next call starts with audio restored.
- A refused `call_dial` or `call_answer` (any `CoreFailure`) fails the action if it is still pending, reports
  the call ended with `failed` and drops the UUID. A dial whose call left the state before its answer arrived
  ends the same way. After a refused `call_answer` the coordinator sends `call_hangup` for the call (it may
  still ring, or be answered already, and CallKit no longer shows it), except for `not_found`, when the call
  is gone.
- The answer to `call_dial` and the `calls` slice that carries the new call reach the main actor in no fixed
  order. A call named by a dial answer is ended by its absence from the state only after a state that
  contains it has been seen.
- A call that leaves the state ends in CallKit once: `remoteEnded` after it was answered or established,
  `unanswered` for an incoming call that only rang, `failed` for an outgoing call that never connected.
  Actions still waiting for the core on that call are failed once; their late answers are dropped.
- An end action is fulfilled at once, drops the UUID and sends `call_decline` for a ringing call or
  `call_hangup` otherwise. An end during an unanswered dial hangs up the call once the core names it.
- Actions on an unknown UUID fail. Hold, mute and DTMF need a connected call; a hold or mute that matches the
  core state is fulfilled without a command. Hold and mute changes made by the core (holding the first call
  for a second one) are reported to CallKit, except while a hold or mute command of the same call is in
  flight, so CallKit's own actions are not echoed back.

### Reporting rules

- Names follow the screen spec, section 5: `{name}` (display name, else the user part of the peer), with
  ` · {account label}` when there are two or more accounts, and `DEV · ` in front in dev mode. The handle is
  the user part of the peer, a phone number when it is only digits, `+`, `*` and `#`, generic otherwise.
- An incoming call is reported when it appears in phase `incoming`. Under DND it is never reported, not even
  after DND is turned off. A consultation call (an outgoing call with `consultFor`) is requested from CallKit
  with `requestOutgoingCall`; its start action is fulfilled without a dial. The call the core starts for
  an accepted transfer request is requested the same way. The wire does not mark it: an outgoing call without
  `consultFor` that first appears in the snapshot in which a `transferRequest` of the previous snapshot is gone
  is taken for it. The rule relies on the core publishing the accepted transfer call and the cleared request in
  one state. The call of a dial cannot appear in that state, because the core refuses to accept a transfer
  request while any call is setting up. Other outgoing
  calls reach CallKit only through a start action.
- `CallKitConfiguration.hail` carries the provider settings: two call groups of one call, holding and DTMF,
  no grouping, no video. A third call is not reported while two are in CallKit (it is reported once one ends)
  and a third start action fails.
- `callKitRejected` drops the UUID and never reports the call again. For an incoming call that CallKit
  refused to show (Do Not Disturb, the block list) it sends `call_decline` with `busy`, which the core answers
  with 486 Busy Here; for a refused consultation or transfer call it sends nothing to the core.
- `Ringback.wanted(calls:audioActive:)` says when the app plays its local ringback: the session is active, no
  call is established and live (held calls do not count), an outgoing call that is not ending rings and none
  has early media. It follows the desktop rule.
- A consultation call that ends before CallKit sends its start action keeps its UUID in a short list (the last
  eight); a late start action for that UUID fails and dials nothing.

### Dependency on I4c

`audio_session` and the `busy` flag of `call_decline` come with slice I4c in the core, so the CallKit adapter
merges after I4c; there is no fallback to a plain `call_decline`, because the app and the core ship together.
A core without them refuses both requests with `invalid_argument`, which the coordinator only records in
`lastFailure`: without `audio_session` the call goes on, but an incoming call that CallKit refused to show
keeps ringing at the caller until the caller gives up.

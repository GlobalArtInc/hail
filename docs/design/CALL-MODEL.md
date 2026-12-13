# Hail call model (C5)

`hail_core::call_model` is a pure reducer: `CallModel::reduce(&self, Input) -> Result<Transition, CommandError>`
(or `apply(&mut self, Input)`). It does no input or output, reads no clock and uses no randomness, so the
same inputs always give the same model and the same actions. A refused command leaves the model unchanged.

The executor (C16, in `hail-client`) owns the I/O. It feeds three kinds of input and performs the returned actions:

| Input | Source | Result |
|---|---|---|
| `Command` | UI or `hail-cli` | validated; `Err(CommandError)` when not allowed in the current state |
| `EngineInput` | `hail_sip::EngineEvent` mapped one to one (ids as plain numbers) | never an error: facts are applied, unknown calls ignored |
| `Reply` | outcome of an engine call the executor made for an action | `DialStarted`, `DialFailed`, `CommandFailed` |

`EngineEvent::EngineStopped` maps to `EngineInput::EngineStopped`. `Registration` and `DtmfReceived` are the
executor's concern, and so is `EventsSkipped`: the model does not reconcile after it, so the executor must take an
engine snapshot and feed `Terminated` for calls that no longer exist.

## Ids

`CallId` is the model's own id, assigned when a call enters a line (a dial, an accepted transfer request or an
incoming call that is not refused), so the UI can refer to a call that the engine has not named yet.
`EngineCall` is the engine's id; the model learns it from `IncomingCall` or from `Reply::DialStarted`. Events
for an engine call the model does not know yet are kept (at most `MAX_LINES`, newest wins) and applied when
`DialStarted` arrives. A hang up before `DialStarted` is sent as soon as the id is known.

## Lines

A call holds one line from the moment it rings or is dialled until the engine reports `Terminated`. The line
count is 1 to 8; stage 1 uses 2 (`DEFAULT_LINES`). With one line there is no call waiting.

## Rules

- Incoming call: with do not disturb on, or with no free line, the model answers `Reject 486` and tells the UI
  (`IncomingRefused`); no line is used. Otherwise the call rings; `IncomingCall.waiting` is true when another
  call exists. Turning do not disturb on does not touch calls that already ring; dialling is always allowed.
- Only one call may want audio. Answering, dialling, starting a consultation and resuming first put every other
  live call on hold; an engine event that makes a call live does the same (`Hold` is emitted, the call is
  `HoldPending` until the engine confirms with `Held`). Answering or dialling while another call is still being
  set up is refused (`CallSettingUp`).
- Hold and resume are idempotent. `Resume` is the line switch. DTMF needs a live call.
- Hang up is idempotent and keeps the line until `Terminated`; an incoming call is declined with `603`
  (the client sends `486` instead for a `call_decline` with `busy`, BRIDGE.md I4c notes).
- Blind transfer: one `REFER`; progress is `Requested`, `Trying`, `Ringing`, `Succeeded` and never goes back;
  `Failed` clears it. The engine ends the call itself on success.
- Attended transfer: `StartConsultation` holds the call and dials the target (any account) as a consultation leg;
  `CompleteTransfer` needs that leg established and sends `REFER` with `Replaces` on the original call, naming the
  consultation call; on success the consultation leg is hung up; on failure the model returns to consulting.
  `CancelConsultation` hangs up the leg only. Whenever a consultation leg ends without a transfer (cancel, busy,
  remote hang up, failed dial) the original call is resumed.
- Transfer requested by the remote side: kept per call until `AcceptTransferRequest` (dials on the same
  account), `RejectTransferRequest` (`603`) or a `Withdrawn` event. One request per call.
- `EngineStopped` ends every call with `EngineShutdown`.
- A failed engine command (`Reply::CommandFailed`) reverts the pending state it set and raises `CommandFailed`.

Tests: `crates/hail-core/tests/call_model` (replay fixtures in `tests/fixtures/call_model/*.replay`, rule
tests, a seeded property test over `CallModel::invariant_violation`).

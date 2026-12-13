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

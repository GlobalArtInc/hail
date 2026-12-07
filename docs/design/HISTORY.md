# Hail call history and directory search (C10)

`hail_core::history` keeps the local call history in the core's SQLite database (`call_history`).
`hail_core::directory` is the client of `GET /api/v1/directory` (SERVER section 7). Both are handles the app creates:
`Core::history()` and `Directory::new(session)`.

## History

- The executor owns the clock and the account mapping. When the call model emits `Notice::CallEnded`, it builds
  `NewEntry::from_call(&record, account, timing)` and awaits `History::record`. `CallTiming` carries the wall-clock
  start, the time the call was answered and the end; the reducer reads no clock.
- Kinds: `Outgoing` (any outgoing call, answered or not; `connected` and `duration` tell them apart), `Answered`,
  `Missed` (an incoming call that ended unanswered for any reason except the user declining) and `Rejected` (the user
  declined or hung up while it rang). Calls the model refused (`IncomingRefused`: do not disturb, no free line) are not
  recorded.
- Idempotence: the key is the model call id together with the start time in milliseconds. Call ids restart at 1 on
  every run, so the id alone would swallow a new call after a restart; a redelivered end of the same call has the same
  pair and `record` returns `false` without a second row or event.
- Accounts: `HistoryAccount::provisioned(issuer, account_id)` or `HistoryAccount::manual(account_id)`.
- Limits: `HistoryLimits` (default 10 000 entries and 365 days). Both are enforced in the transaction of every
  `record` and at the start of every first page (the oldest by start time go first). `Core::history_with` takes
  other limits. An entry that the limits remove in its own transaction (older than the age limit, or older than every
  entry of a full history) is not kept, and `record` returns `false` for it.
- Queries: `page(HistoryQuery)` returns up to 200 entries newest first, ordered by start time and row id, and a
  `HistoryCursor` that continues strictly after the last entry (`started_ms`, `id`), so pages never repeat or skip an
  entry that exists at both reads. `search` is a case-insensitive substring of the number or URI and the display name
  (at most 64 characters, no control characters, `%` and `_` are plain text). Runs of white space count as one space
  in both the query and the searchable copy of the number and name; the stored name is shown as it arrived.
  `delete(id)` and `clear()` remove entries; `purge_issuer(issuer)` removes the entries of one issuer.
- Events: `CoreEvent::HistoryChanged` after a kept new entry, a delete, a non-empty clear or purge, a sign-out wipe
  and any removal by the limits (in `record` or on a first page); it carries no data. A `record` that keeps nothing
  and removes nothing publishes no event.
- Privacy: numbers and names are stored in the database only. The only log line is at info level and carries the kind;
  `Debug` of entries, queries and cursors omits numbers, names and search text. Untrusted text from SIP is stripped of
  control characters and cut to 512 (peer), 256 (name) and 256 (account) characters.

## Sign-out

DESIGN section 3 lists what revocation removes. The history of provisioned accounts is added: the wipe of
`hail_core::provisioning` (sign-out, `device_revoked`, `session_revoked`, `invalid_grant`) deletes every history row of
the issuer in the same transaction as the profile cache. Manual accounts and rows of other issuers stay.

`History::record` does not know which issuers were wiped. A call that the wipe itself ends (its lines go first, so the
end reason is `AccountRemoved`) and that is recorded after the wipe has finished would stay on the device until the next
wipe. The executor (C16) closes this gap in two steps. It writes the record of a provisioned call only while the
session the call started in is the signed-in one and is not ending (`Provisioning::is_ending`, set before the wipe
starts, and the status is neither `Revoked` nor `SignedOut`). When the client sees `Revoked` after a wipe the server
caused, it purges the history of that issuer once more (`History::purge_issuer`) through the same queue that writes
records, so a record queued before the revocation lands first and is removed by the purge. Rows of manual accounts
and of other issuers stay.

## Directory client

- `Directory::search(DirectoryQuery)` sends `GET /api/v1/directory?q=&limit=&cursor=` through the session's HTTP client
  (bearer token, `Hail-Client`, TLS rules of C6). Text is trimmed and its white space collapsed, at most 64 characters
  without control characters; `limit` 1 to 50 (default 20); the cursor is the opaque `next_cursor` of the previous page.
  Invalid input is refused before anything is sent.
- One request runs at a time. A new `search` ends the one in flight (and any waiting one) with `Superseded` and its
  request is dropped; only the newest search is sent.
- `401` refreshes the access token once (single flight in `Session`) and repeats the request; a second `401` is
  `Unavailable`, as in provisioning. An ended session is `SessionEnded`.
- `429` is `RateLimited { retry_after }` with the server's `Retry-After` (default 10 seconds, at most 300); until it
  ends further searches fail the same way without a request. A `5xx` reply is `Unavailable`; its `Retry-After`, if
  any, blocks in the same way, and `Unavailable.retry_after` is the capped delay the client blocks for. The client
  also keeps at most 60 requests per minute. A network failure is `Unreachable`.
- Entries are `id`, `name`, `extensions`, `email`, `department` and `source`, the issuer of the session the entry came
  from. A page with more entries than asked for, or with an entry without id or name, is `InvalidResponse`. Fields the
  server may add are ignored.
- The search text is not logged and not in `Debug`; the only log line, at debug level, carries the counts.

## Not covered yet

- The directory result is not cached; there is no handling of the `directory_changed` event (not written by the server
  yet).
- Calls refused by the model are not in the history.
- NFC normalisation of the search text is left to the server.

# Hail provisioning sync (C7)

`hail_core::provisioning` keeps the SIP lines of the engine in step with the server profile of one
signed-in session. `Provisioning::start(core, session, engine, config)` spawns one task on the core
runtime; the handle offers `snapshot()`, `sync_now()`, `sign_out()` and `shutdown()`, and every change of
the snapshot raises `CoreEvent::ProvisioningChanged`. One `Provisioning` runs per issuer at a time: the
app stops the old one (`sign_out` or `shutdown`) before it starts another for a new session, because
both would share the stored passwords and the engine keys of that issuer.

## Engine contract

The core does not link the SIP engine; the app hands it an `AccountEngine`:

- `apply(key, line, credentials)` adds the line under `key` (the profile account id) or replaces the
  line already there. The engine owns `credentials` and drops them when it is done; `SipCredentials`
  carries the password as `hail_proto::Secret`, which is wiped from memory when dropped.
- `remove(key)` removes the line; an unknown key is not an error.
- The sync may drop an `apply` future before it completes (revocation preempts it). The engine must
  keep such a key removable: a later `remove(key)` takes away whatever the dropped call left behind.
- `Line` is the profile account as received plus the policy values a line depends on
  (`srtp_required`, `allowed_codecs`, `codecs.desktop`). Mapping them onto the engine's own account
  settings is the engine adapter's job.

## Sync

- On start the cached profile (SQLite, issuer key, received JSON, ETag and the time of the last
  answer) is applied at once with the stored passwords, so lines come up while the server is down.
  Then the profile is fetched.
- `GET /api/v1/me/profile` sends `If-None-Match` with the cached ETag; `304` keeps the cached profile
  and refreshes the time of the last answer. A profile with another `schema_version` is not applied:
  the cached one stays and the status is `UpdateRequired`.
- Accounts are planned with `Profile::account_states` and the capabilities of the `Hail-Client` header.
  An account with a `requires` token the client lacks, a malformed account, an id outside
  `[A-Za-z0-9._~-]{1,128}` (or `.`, `..`) and a repeated id are listed as needs update and never reach
  the engine. Removed lines go first, then new, changed and earlier failed lines in id order.
- A line is applied right after its password is fetched with
  `POST /api/v1/me/accounts/{id}/credentials`. The password goes to the secret store
  (`SecretKind::SipPassword`, key `sip_password <issuer> <account id>`) and to the engine, nowhere
  else; SQLite keeps only the account id, `auth_user` and `realm`, written before the password so a
  wipe always finds it. When the server cannot be reached the stored password is used. A `4xx`
  refusal (`404`, `409`) removes the line and its stored password. A line removed from the profile
  loses its stored password too.
- A `401` on any call refreshes the access token and retries once. When the refresh answers
  `invalid_grant` the session has ended (revoked device or session, disabled user) and everything is
  wiped. A `401` again after a successful refresh counts as the server being unavailable, because key
  rotation on the server can cause it.
- Polling: every 6 hours while the event stream is connected, every 60 seconds while it is not, and
  after a failure with exponential backoff from 1 second to 5 minutes, each delay drawn from the
  upper half of its ceiling.

## Events

- One WebSocket to `/api/v1/events` with `Authorization: Bearer` and `Hail-Client`, over the same TLS
  configuration as the HTTP client (`wss` for an `https` issuer, `ws` only for a loopback issuer in
  development). Messages and frames are limited to 64 KiB.
- `profile_changed` and `resync` trigger a sync; a first connection without a last event id triggers
  one too, because the server starts such a stream at its newest event. `device_revoked`,
  `session_revoked` and close code `4003` wipe everything. Close code `4001` and a `401` on the
  handshake refresh the token; a refresh that answers `invalid_grant` wipes everything.
- The id of the last well-formed event (at most 64 characters) is kept in memory and sent as
  `last_event_id` on reconnect. Malformed messages and unknown event types are ignored.
- Reconnects use the same backoff as polling; a connection that stayed up for 30 seconds resets it, and
  `Retry-After` on `429` or `503` is honoured up to the maximum delay. A stream silent for 75 seconds is
  closed (the server pings every 30 seconds).

## Revocation and sign-out

Revocation preempts any request in flight. The wipe deletes the stored password of every account the
sync knows (applied lines, recorded credentials, accounts of the cached profile), then removes every
line from the engine, then deletes the cached profile and the credential records, and finally signs
the session out locally, which forgets the refresh token. The status becomes `Revoked` or `SignedOut`
with `complete: false` when a password, a line or the cache could not be removed; records of passwords
that could not be deleted stay so a later wipe finds them. The task then ends.

## Offline grace

Lines and stored passwords stay while the server cannot be reached. When the time since the last
answer exceeds the policy `offline_grace_days` (default 7), the lines are removed from the engine and
shown as paused; passwords and the cache stay. The next answer from the server applies the profile
again with freshly fetched passwords. Grace is measured on the wall clock of the auth client.

## Not covered yet

- The engine adapter over `hail_sip::SipEngine` and its mapping of profile fields the engine does not
  model (transport `auto`, DTMF `inband`, `register: false`, TLS pins).
- `api` and `min_client_version` from discovery are not checked before the first API call.
- Starting while the server is down still needs a discovered `Server` for `AuthClient::restore`.
- A password changed on the server without a profile change reaches the client only when the line is
  applied again.

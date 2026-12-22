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
- `remove(key)` removes the line; an unknown key is not an error. It should finish within
  `ENGINE_REMOVE_TIMEOUT` (2 seconds): the sync stops waiting after that, keeps the line as not removed
  and tries again later. Several lines are removed concurrently, so unregistering at a slow PBX does not
  add up line by line.
- The sync may drop an `apply` future before it completes (revocation preempts it). The engine must
  keep such a key removable: a later `remove(key)` takes away whatever the dropped call left behind.
- `Line` is the profile account as received plus the policy values a line depends on
  (`srtp_required`, `codecs.desktop`). Mapping them onto the engine's own account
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
- A new line, or a line whose account changed in the profile, is applied right after its password is
  fetched with `POST /api/v1/me/accounts/{id}/credentials`. A line whose account is unchanged (only the
  policy changed, or the engine refused it before) is applied again with its stored password and asks
  the server only when no password is stored. The password goes to the secret store
  (`SecretKind::SipPassword`, key `sip_password <issuer> <account id>`) and to the engine, nowhere
  else; SQLite keeps only the account id, `auth_user`, `realm` and SHA-256 digests of the account the
  password was fetched for and of its registrar. The record is written in three steps: first without
  digests (so a wipe always finds the password), then the password, then the digests. A record
  without digests (the secret store refused the password, or the process stopped in between) never
  counts as current or as belonging to any registrar, so its password is asked for again, after a
  restart too.
- Credentials count as delivered only for the account asked for, with a user name, a password and
  the account's own `credential_mode`, `static` or `edge`; any other answer is an invalid body. An
  `edge` account registers its line at the edge from `edge {uri}` (a `sips:` URI, or `sip:` with
  `;transport=tls`, with a host), not at the PBX: AOR `sip:<auth_user>@<edge host>` over TLS, every
  request routed through the edge, a 600 s registration interval, and SRTP, codecs, DTMF and STUN of
  its SIP server.
- Only `404` with code `account_not_found` and `409` with code `credential_mode_unsupported`,
  `no_credentials` or `account_unusable` are a refusal: the line and its stored password are removed.
  Any other answer (another `4xx` such as one from a proxy, `429`, `5xx`, a network failure, an invalid
  body) uses the stored password; without one the line waits as `NoCredentials`. A line removed from
  the profile loses its stored password too.
- A changed account falls back to its stored password only while its registrar is the same: the
  registrar digest covers `aor`, `credential_mode`, `edge` and the `sip_server` fields that decide
  where a digest response goes and whom the client trusts there (`id`, `domain`, `port`,
  `registrar`, `outbound_proxy`, `force_outbound_proxy`, `transport`, `custom_dns`,
  `allow_self_signed`, `ca_pins`). Such a line runs on credentials fetched for the earlier account; a
  change of only labels or line settings (for example `display_name`) keeps it running. Its password is
  asked for again on every line retry until the server delivers one; meanwhile the line is not applied
  to the engine again and the snapshot lists a problem for it. The digest stored with the credentials
  marks them as fetched for another account, so the request is repeated after a restart too.
- When the registrar changed, the earlier password is never sent to the new one: the line is removed
  from the engine, shows `NoCredentials` and its password is asked for again on every line retry
  until the server delivers one.
- A line left as `NoCredentials` or `Failed` (the engine refused it), a line on credentials of its
  earlier account, or one the engine did not remove, is retried before the next poll, with the
  backoff below and not earlier than a `Retry-After` of the server (up to the maximum delay). The
  status stays `Online`; the line state or the problem list shows the problem.
- A `401` on any call refreshes the access token and retries once. When the refresh answers
  `invalid_grant` the session has ended (revoked device or session, disabled user) and everything is
  wiped. A `401` again after a successful refresh counts as the server being unavailable, because key
  rotation on the server can cause it, and waits for the backoff. The profile, the credentials
  endpoint and the event stream share one series: after a refresh, a `401` on any of them refreshes
  nothing and joins the series, and the series ends only when every channel in it has been answered
  by the server again: the profile or the credentials endpoint with `2xx`, `304` or one of the
  refusals above, the stream by a connection. A proxy or a missing scope that rejects one channel,
  or all of them, therefore costs one rotation of the refresh token, not one per round and line,
  while the other channels keep working. Until the series ends, a token the server rejects early is
  replaced only when it runs out; an access token that runs out is still renewed when it is next
  needed.
- Polling: every 5 minutes while the event stream is connected (the server does not yet write a
  `profile_changed` event when an administrator adds or changes an account, so the poll is what
  delivers it), every 60 seconds while it is not, and
  after a failure with exponential backoff from 1 second to 5 minutes, each delay drawn from the
  upper half of its ceiling and not shorter than a `Retry-After` of the server (up to the maximum).

## Events

- One WebSocket to `/api/v1/events` with `Authorization: Bearer` and `Hail-Client`, over the same TLS
  configuration as the HTTP client (`wss` for an `https` issuer, `ws` only for a loopback issuer in
  development). Messages and frames are limited to 64 KiB.
- `profile_changed` and `resync` trigger a sync; a first connection without a last event id triggers
  one too, because the server starts such a stream at its newest event. `device_revoked`,
  `session_revoked` (recognised by `type` alone, even when `id` or `time` is missing or malformed) and
  close code `4003` wipe everything. Close code `4001` and a `401` on the
  handshake refresh the token; a refresh that answers `invalid_grant` wipes everything. Another `401`
  on a handshake after a refresh of the same series (see Sync), waits for the backoff without
  refreshing again; while the stream is down the fallback poll still finds an ended session once
  the access token runs out.
- The id of the last well-formed event (at most 64 characters) is kept in memory and sent as
  `last_event_id` on reconnect. Malformed messages and unknown event types are ignored.
- Reconnects use the same backoff as polling; a connection that stayed up for 30 seconds resets it, and
  `Retry-After` on `429` or `503` is honoured up to the maximum delay. A stream silent for 75 seconds is
  closed (the server pings every 30 seconds).

## Network change

Stage 1 recovers registration and sync after the host moves to another network (another Wi-Fi, a
VPN coming up, the network coming back) without a restart. Moving a call in progress to the new
network (re-INVITE, ICE restart) is stage 2, roadmap I7.

- Detection (`hail_core::network`): every 3 seconds the client reads the non-loopback,
  non-link-local addresses of the interfaces that are up and the source addresses of the default
  IPv4 and IPv6 routes. IPv6 addresses are compared by their /64 prefix, so a new privacy address
  in the same network is not a change. A different set is reported once it has held for 1 second; a
  different order of the same addresses, or a change that reverts within that second, is not
  reported.
  `NetworkWatch` is the source; the system one lists interfaces with `getifaddrs`.
- HTTP: the client drops its connection pool on a change. Requests time out after 30 seconds, idle
  pooled connections are dropped after 30 seconds, and TCP keepalive gives up on a silent connection
  after about 30 seconds (first probe after 15 seconds, then three probes 5 seconds apart), so a dead
  connection is not reused for long when a change goes unnoticed.
- Sync: a change resets the backoff and syncs at once. The event stream is closed and reopened at
  once with the last event id, and a pending reconnect does not wait for its backoff.
- SIP engine: a change re-reads the local addresses and DNS servers, rebuilds the SIP transports
  (new sockets on the current addresses, skipping an address that cannot be bound yet) and
  registers every line at once. 35 seconds later (longer than the 32 seconds a REGISTER transaction
  may run) every line registers once more: a refresh that was in flight during the change can finish
  on the new transport and be followed by the removal the replaced registration sends, which would
  otherwise leave the line without a binding until its next refresh. A later change moves this check
  instead of adding another. While a call or an
  outgoing call attempt exists the rebuild waits until the last one ends, so a false alarm never cuts
  a call's signalling; a call that was really on the old network is lost either way.
- A REGISTER that fails with a network error or a timeout (the line shows Waiting for network) is
  retried after 2, 4, 8, 16, 32 and then every 60 seconds, whatever the registration interval, until
  it succeeds, the line is removed or the engine stops; a success or a network change starts the
  series again. Each line has at most one retry pending. A rejected registration (401, 403, 407) is not
  retried by this rule.
- PBX requirement: the new sockets use new ephemeral ports, so a line registers a new contact while
  the PBX keeps the old one until it expires. The PBX must accept several contacts per line or
  replace the old contact when the line registers from a new address (Asterisk PJSIP: `max_contacts`
  above 1 and `remove_existing=yes`). Without that a REGISTER after a network change is refused,
  the line shows the PBX's refusal (a bare 403 reads "Refused by the PBX" and its hint names a wrong
  password and the device limit; a reply that names the limit reads "Device limit reached"), and
  recovery over UDP can take several minutes until the old contact expires and a later attempt of the
  SIP stack succeeds.

## Revocation and sign-out

Revocation preempts any request in flight. The wipe deletes the stored password of every account the
sync knows (applied lines, recorded credentials, accounts of the cached profile), then removes every
line from the engine (concurrently, each bounded by `ENGINE_REMOVE_TIMEOUT`), then deletes the cached
profile, the credential records and the call history of the issuer's provisioned accounts (`CoreEvent::HistoryChanged`
follows; manual accounts and other issuers keep theirs, see `HISTORY.md`), and then signs the session out locally, which forgets the
refresh token. The snapshot drops the wiped lines as soon as the wipe is done; only after the
sign-out the status becomes `Revoked` or `SignedOut` (with `complete: false`
when a password, a line or the cache could not be removed), so a sign-in the app starts on seeing it
keeps its new refresh token, which is stored under the same key. The local sign-out first revokes the
refresh token at the server, so the status can wait for that request (up to the HTTP timeout of 30
seconds) when the server is slow. Records of passwords that could not be deleted stay so a later wipe
finds them.

The wipe runs in its own task on the core runtime, so dropping or shutting down the `Provisioning`
handle does not interrupt it. `sign_out()` returns after the first pass (`WipeIncomplete` when it was
not complete). An incomplete wipe is repeated with the backoff above until it completes, until the core
stops, or until a new `Provisioning` starts for the same issuer on the same core; the new one takes
over, and the credential records that were kept let its own wipe find what is left.

`wipe_without_session` wipes an issuer when no `Provisioning` runs for it and no session is at hand (a
stored session that cannot be restored, or whose refresh token is gone). It deletes the password of every
recorded credential, then the cached profile, the credential records and the call history of the issuer's
provisioned accounts, and publishes `CoreEvent::HistoryChanged`. It removes no lines from the engine; a
`Provisioning` that stopped abnormally may leave its lines there until the process ends. A password is saved only after its credential record, so the records find every
stored password. It returns `WipeIncomplete` when a password or the cache could not be removed; the
records of those passwords stay for the next attempt. It does not touch the refresh token.

## Offline grace

Lines and stored passwords stay while the server cannot be reached. When the time since the last
answer exceeds the policy `offline_grace_days` (default 7), the lines are removed from the engine and
shown as paused; passwords and the cache stay. The next answer from the server applies the profile
again with freshly fetched passwords. Grace is measured on the wall clock of the auth client.

## Storage

The registrar digest of the stored credentials comes with a migration of its own. Records written
before it have none, so their passwords are asked for again before they are sent to a changed
account.

## Not covered yet

- The engine adapter over `hail_sip::SipEngine` and its mapping of profile fields the engine does not
  model (transport `auto`, DTMF `inband`, `register: false`, TLS pins).
- `api` and `min_client_version` from discovery are not checked before the first API call.
- Starting while the server is down still needs a discovered `Server` for `AuthClient::restore`.
- A password changed on the server without a change of its account in the profile reaches the client
  only when the line is applied again without a stored password.
- The profile cache and stored passwords are keyed by issuer only, not by the signed-in user, and a
  second running `Provisioning` for one issuer is not refused (the app must not start one).
- An incomplete wipe is repeated only while the core runs. After a restart nothing removes the
  passwords it left behind until the next session for the same issuer wipes; their credential records
  stay so that wipe finds them.
- A line on credentials of its earlier account shows as `Active`; only the problem list tells it
  apart.

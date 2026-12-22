# Hail edge

The edge is an optional Kamailio that a publisher runs next to the Hail server so that a phone whose app is
closed can still be reached. For every account in `edge` credential mode it holds one registration with the
account's SIP server (the upstream PBX or provider) on behalf of the user, and every device line of the
account registers at the edge instead of at the PBX. Calls from the PBX are forked to the lines that are
registered; calls from a line are sent to the PBX under the account's identity.

Nothing in the repository starts the edge by default: it is not in `deploy/compose.yaml`, its Quadlet unit
`hail-sip-edge.container` lives in `deploy/quadlet/sip-edge/`, outside the files the deployment guide copies
(the `hail-edge.network` next to the server units is the reverse-proxy network and has nothing to do with
it), and in the interop lab it is behind the compose profile `edge`. Accounts use it only when the server
offers `credential_mode = edge` for them.

This is the base of the edge (slice E-1). Waking a phone with a push when a call arrives for a line that is
not registered (E-2) and the server side that writes the edge tables, holds the secrets and calls the RPC
come later. There is one edge per organisation; it keeps contacts and dialogs in memory, has no generated
configuration (everything per account or device is a database row) and no high availability.

## Image

`Containerfile` builds `FROM` the same Kamailio image the interop lab pins
(`ghcr.io/kamailio/kamailio:6.0.9-trixie`, by digest) and only copies `kamailio.cfg` and `tls.cfg` to
`/etc/hail-edge/`, the health check `healthcheck.py` to `/usr/local/lib/hail-edge/` and the repository's
`LICENSE` to `/usr/share/doc/hail-edge/`. The build context is the
repository root, the build runs no commands, so it needs no emulation on arm64 hosts; the image itself is
`linux/amd64` only.

```
podman build --platform linux/amd64 -f edge/Containerfile -t localhost/hail-edge .
podman run --rm --platform linux/amd64 --env-file <settings> localhost/hail-edge -c -f /etc/hail-edge/kamailio.cfg
```

The second command is the configuration check (`kamailio -c`); it needs the settings below in the
environment, like a real start. The build arguments `HAIL_EDGE_VERSION`, `HAIL_EDGE_REVISION` and
`HAIL_EDGE_CREATED` fill the `org.opencontainers.image.version`, `revision` and `created` labels.

CI. The workflow `build-image` builds and pushes the image as `docker.io/globalartltd/hail-edge` (tags
`<timestamp>-<short sha>` and `latest`, `linux/amd64`) next to `hail-server`, on the same triggers. Its
`org.opencontainers.image.licenses` label is `GPL-2.0-or-later AND MIT`, the value of the `Containerfile`. It passes the
tag `<timestamp>-<short sha>` as `HAIL_EDGE_VERSION` and the build time (UTC, RFC 3339, the same second as the tag) as
`HAIL_EDGE_CREATED`, and sets the commit as `org.opencontainers.image.revision` through its own labels. The job `edge`
of the workflow `interop` builds the image as `localhost/hail-edge:lab`, runs the configuration check above with the lab
values of the settings, then runs `scripts/edge-tests.sh`, and uploads `interop/.generated/edge-report` as the artifact
`edge-report`.

Licence. Kamailio is GPL-2.0-or-later. It runs unmodified, as its own process in its own container, and is
not linked with any Hail code; Hail talks to it over SIP, HTTP and the database. The configuration files and
the `Containerfile` are MIT like the rest of the repository; the MIT text is in the image at
`/usr/share/doc/hail-edge/LICENSE`. The `org.opencontainers.image.*` labels describe the Hail layer
(`licenses="GPL-2.0-or-later AND MIT"`, `source` and `url` this repository, the base image name and digest).
The labels of the upstream image are kept as `dev.globalart.hail.base.*` (version, revision, url, authors,
created), and `dev.globalart.hail.kamailio.*` name the Kamailio version, its licence, its source archive
(`https://github.com/kamailio/kamailio/archive/refs/tags/6.0.9.tar.gz`) and the Debian package repository
the base image installs from (`deb https://deb-archive.kamailio.org/repos/kamailio-6.0.9 trixie main`,
packages `6.0.9+bpo13`). The GPL-2 text is in the image at `/usr/share/common-licenses/GPL-2` and Kamailio's
copyright file at `/usr/share/doc/kamailio/copyright`. `docs/DEPLOYMENT.md` section 10 has the source offer.

## Settings

All settings come from the environment and become `#!define` values when Kamailio reads the
configuration. Every one of them except `HAIL_EDGE_MAX_CONNECTIONS_PER_IP` is required: a missing variable
stops Kamailio at start with `env variable not defined`.

| Variable | Define | Meaning | Lab value |
|---|---|---|---|
| `HAIL_EDGE_DOMAIN` | `EDGE_DOMAIN` | Domain of the device lines (`sip:<line_user>@<domain>`) and the digest realm the edge challenges with | `edge.lab` |
| `HAIL_EDGE_PUBLIC_ADDR` | `EDGE_PUBLIC_ADDR` | Host name or address the edge advertises in Via, Record-Route and the upstream Contact (`<l_uuid>@<addr>:5060`); with TLS devices it should be the name in the certificate | `edge.lab` |
| `HAIL_EDGE_LISTEN_IP` | `EDGE_LISTEN_IP` | Address the SIP sockets bind to (UDP and TCP 5060, TLS 5061). An IPv6 address goes in brackets (`[2001:db8::10]`, `[::]` for every address): Kamailio reads the value as part of `listen=udp:<value>:5060`, and without brackets the port becomes part of the address | `0.0.0.0` |
| `HAIL_EDGE_DB_URL` | `EDGE_DB_URL` | `postgres://hail_edge@<host>:<port>/<database>`, without a password; see "Reaching the database" | `postgres://hail_edge@edge-db.lab:5432/hail` |
| `HAIL_EDGE_PBX_SOURCES` | `EDGE_PBX_SOURCES` | Comma-separated list of 1 to 16 CIDR blocks, IPv4 `/8` to `/32` or IPv6 `/32` to `/128` (spaces around an entry allowed), of every address the PBX signals from, including the address in the Contact of its answers; trusted only on UDP and TCP 5060, see "Listeners" | the lab Postgres and PBX addresses, `/32` each |
| `HAIL_EDGE_RPC_LISTEN` | `EDGE_RPC_LISTEN` | `<private address>:<port>` of the JSON-RPC listener; never a public address | `127.0.0.1:5080` |
| `HAIL_EDGE_MAX_CONNECTIONS_PER_IP` | `EDGE_MAX_CONNECTIONS_PER_IP` | Optional, default 64: how many TCP and TLS connections one source address may hold at once (`tcp_accept_iplimit`); see "Known limits" | not set (64) |

The database password is not a setting. libpq reads it from the file named by `PGPASSFILE`
(`<host>:<port>:<database>:hail_edge:<password>`, mode 0600 or stricter), and `PGSSLMODE` and
`PGSSLROOTCERT` control TLS to Postgres. The image sets `PGSSLMODE=verify-full`, so a missing setting never
falls back to plain text; `verify-full` needs the host in `HAIL_EDGE_DB_URL` to be a name (or address) that
the Postgres server certificate carries. The lab sets `PGSSLMODE=disable` for its plain local database.

Database timeouts. `db_postgres` has `timeout` 3 and `retries` 0. The module turns `timeout` into two
limits: the socket receive and send timeout of every query (3 s), and libpq's `connect_timeout`, which it
sets to `timeout + 3` (6 s) and which covers the whole reconnect including the startup exchange. When
Postgres stops answering while its host still accepts TCP (a paused or overloaded server, a path that drops
replies), the first request of a SIP worker that needs the database waits 3 s for the reply of its query,
then the module resets the connection once (`PQreset`, up to 6 s) before it gives up: 9 s to the 503. That
is the 9.0 s the lab measured. A worker whose connection already broke during the same outage resets at the
start of its next query and once more after the failed send: up to 12 s. A server that refuses connections
(port closed, host up) fails the reset at once, so such requests take about 3 s. The lab limit for the
paused-database check is 10 s: the 9 s above plus 1 s for the probe's own round trips. A shorter
`timeout` shortens all of these (with `timeout` 1: 1 + 4 = 5 s) at the price of failing slower queries under
load; it is a deployment choice that has not been made.

Secrets, mounted as files:

- `/run/secrets/tls_cert` and `/run/secrets/tls_key`: the certificate and key the devices see on port 5061
  (a public CA in production, the lab CA in the lab). The device side accepts TLS 1.2 with ECDHE and AES-GCM
  or ChaCha20 only, and TLS 1.3.
- `/run/secrets/upstream_ca`: the CA list of the TLS client section, the only file it would trust for a PBX
  over TLS; the system bundle is never used. It is the Podman secret `hail-sip-edge-upstream-ca`. The
  upstream leg is UDP only for now (TLS to the PBX is a later slice), so nothing uses the file yet, but
  Kamailio loads it at start, so it must hold at least one PEM certificate (any CA the operator trusts, for
  example the provider's). The edge verifies the chain but not the host name, see
  "Known limits". `tls.cfg` is not run through the preprocessor, so the path is fixed, not a setting.
- `/run/secrets/rpc_token`: the bearer token of the RPC listener, 32 to 128 characters of
  `[A-Za-z0-9._~+/=-]` (for example `openssl rand -hex 32`), the Podman secret `hail-sip-edge-rpc-token`.
  The Hail server gets the same secret. The edge reads the file for every HTTP request, so a missing or
  malformed token refuses every request (401) and logs an error; nothing falls back to an open RPC.
- `/run/secrets/pgpass` and `/run/secrets/db_ca`: above.

## Listeners

| Socket | Who uses it |
|---|---|
| UDP and TCP 5060 | the PBX: its INVITEs to the account and its in-dialog requests; the edge's upstream REGISTER and calls go out from it |
| TLS 5061 | the devices only. A request over TLS is a device request even when its source is in `HAIL_EDGE_PBX_SOURCES`, which is why the upstream leg is UDP only (see "Known limits") |
| TCP `HAIL_EDGE_RPC_LISTEN` | JSON-RPC and `/metrics` over HTTP from the Hail server, behind the bearer token, nothing else |

`HAIL_EDGE_PBX_SOURCES` is split once at start (`event_route[htable:mod-init]`) into separate blocks that
every request on 5060 is checked against with `is_in_subnet`. When the value is not a comma-separated list
of CIDR blocks, has an empty entry, an IPv4 block wider than `/8` or an IPv6 block wider than `/32` (so
`0.0.0.0/0` or `::/0` can never make every source the PBX), or more than 16 entries, the edge trusts no source
as the PBX and logs a `CRITICAL` line at start; it still starts, so the health check passes, but every PBX
request then gets the answer a device would get.

## Database contract

The tables live in the schema `edge` of the Hail database and are created by the server migration
`crates/hail-server/migrations/0020_edge.sql`. The server owns and writes the base tables; the edge reads only
the views and `edge.version`, through the role `hail_edge`.

Base tables (written by the server):

- `edge.edge_line`, one row per device line, that is per (device, account) pair: `id`, `org_id`,
  `account_id` and `device_id` (both deleted with their account or device), `line_user` (globally unique,
  lower case only, `[a-z0-9._-]{1,64}`, the digest user and the user part of the line AOR; the edge
  compares AORs case-sensitively), `domain` (must be the `HAIL_EDGE_DOMAIN` of the edge, host name syntax),
  `secret_ref` (the line password in the server's secret store, under the KEK), `ha1`
  (`md5(line_user:domain:password)`, lower-case hex; the edge realm is the domain), `created_at`.
- `edge.edge_upstream`, one row per edge-mode account: `org_id`, `account_id` (primary key with `org_id`;
  its text form is the registration's `l_uuid`), `username` (the account's user at the PBX,
  `[A-Za-z0-9._~+%=!*-]{1,64}`, it goes into SIP URIs), `auth_username` (the digest user name for the PBX, 1
  to 128 characters without `"`, `\` or control characters; it may contain `@`, as in `alice@example.com`,
  which has nothing to do with the device-side rule that a line's digest user name must not have one),
  `domain` (the PBX domain of the account, used in the REGISTER and as the
  domain of calls from the lines; host name or bracketed IPv6), `realm` (the PBX's digest realm,
  `[A-Za-z0-9._~+:-]{1,64}`), `host` and `port` (where requests go), `transport` (`udp` only, the database
  refuses anything else; TLS to the PBX is a later slice), `auth_ha1`
  (`md5(auth_username:realm:password)`; the database never holds the PBX password), `expires` (60 to 3600
  seconds, default 600), `state` (`active` or `disabled`), `contact_addr` (optional, the host of the Contact
  of this registration: a host name, an IPv4 address or a bracketed IPv6 address, then an optional
  `:<port>` from 1 to 65535 and an optional `;transport=udp`, 253 characters at most; the IPv6 check is on
  the shape only, three to eight groups of up to four hex digits or a trailing IPv4 address, not every rule
  of RFC 4291; empty means `<HAIL_EDGE_PUBLIC_ADDR>:5060`), `created_at`, `updated_at`. The checks keep spaces, quotes, `;`, `,`,
  `<`, `>` and control characters out of every value the edge copies into a SIP URI, and quotes,
  backslashes and control characters out of `auth_username`, which only goes into a quoted digest field; an
  account whose PBX values do not fit cannot use edge mode.

Views (read by the edge; names and columns are the ones Kamailio's modules expect):

- `edge.subscriber` (`username`, `domain`, `ha1`, `ha1b`), for digest checks of the lines (`auth_db`).
  `ha1b` is `md5('ha1b:' || ha1)`, a value nobody can turn into a digest response, and the edge refuses a
  digest user name with a domain part before it looks at the database: a device sends the bare
  `line_user`.
- `edge.line` (`account_uuid`, `line_user`, `domain`), the lines of an account, for forking calls and for
  finding the account of a calling line.
- Both views show a line only while its device is `active`, the device's user (`app_user`) is `active`,
  the account is assigned to that user (an `assignment` row with the user, or with a group the user is a
  member of), the account's `credential_mode` is `edge` and the account's `edge_upstream` row exists with
  `state = 'active'`. Anything else takes effect at the next request: the line gets 401 or 407 and falls out
  of the fork list. Contacts and calls of a line that just lost one of these stay until they expire or end;
  removing them at once is server work (see "Known limits").
- `edge.uacreg` (`l_uuid`, `l_username`, `l_domain`, `r_username`, `r_domain`, `realm`, `auth_username`,
  `auth_password` always empty, `auth_ha1`, `auth_proxy` = `sip:<host>[:<port>];transport=<transport>`,
  `expires`, `flags`, `reg_delay` = 0, `contact_addr`, `socket` empty), for the upstream registrations
  (`uac`). `flags` is 0 only while the row's `state` is `active` and the account's `credential_mode` is
  `edge`, otherwise 1, so the edge never registers an account that left edge mode, even after a restart. It
  is not filtered, so a disabled row reaches the edge.
- `edge.version`, the table versions Kamailio checks, keyed by the table names the configuration uses:
  `edge.subscriber` 7 and `edge.uacreg` 5 (Kamailio 6.0).

The views look rows up through expression indexes on `account_id::varchar`, the same expression the views
expose.

### RPC

The server calls the edge on `HAIL_EDGE_RPC_LISTEN`:

```
POST http://<HAIL_EDGE_RPC_LISTEN>/RPC
Authorization: Bearer <token>
{"jsonrpc":"2.0","method":"<method>","params":["<parameter>"],"id":<integer>}
```

Every request needs exactly one `Authorization: Bearer <token>` header with the token of
`/run/secrets/rpc_token`; anything else gets 401 with an empty body and a warning in the log. The edge
compares the SHA-256 of the given token with the SHA-256 of the file's token, not the tokens themselves:
Kamailio has no constant-time string compare, and the time of a compare of two digests tells nothing about
the token. After the token come the method and parameter checks: a method that is not listed gets 403, a
parameter of the wrong form or an `id` that is not an integer 400, anything but `POST /RPC` and
`GET /metrics` 404, all with an empty body.

| Method | Parameter | Answer |
|---|---|---|
| `uac.reg_refresh` | account id | the JSON-RPC response of `uac`: `{"result":{}}`, or an `error` member (404 when the edge has no such record) |
| `uac.reg_unregister` | account id | the same (the edge adds the `l_uuid` attribute the command needs) |
| `uac.reg_remove` | account id | the same |
| `uac.reg_info` | account id | `{"result":{"l_uuid","flags","expires","diff_expires","timer_expires","reg_init","reg_delay"}}` only; the raw answer of `uac` also carries `auth_ha1` and the other account values, so the edge copies only these integer fields. `flags` is the `uac` bit set (1 disabled, 2 ongoing, 4 online, 8 auth sent, 16 init); `diff_expires` is the number of seconds to the next REGISTER |
| `ul.lookup` | `line_user` (`[a-z0-9._-]{1,64}`) | `{"result":{"line_user","contacts":<n>}}`, the number of contacts of the line, 0 when it has none |

An `error` answer of `uac.reg_info` and `ul.lookup` carries only `error.code`. When the command ran, the HTTP
status is 200 whatever the JSON-RPC result. `jsonrpcs` runs with `transport` 1, HTTP only through `xhttp`:
no FIFO and no datagram socket, so nothing in the container (not even `kamcmd`) reaches other RPC commands.

`GET /metrics` with the same token answers in the Prometheus text format (`xhttp_prom`, every Kamailio
statistic): among them `usrloc` `registered_users` and the `location` contacts, `dialog` `active_dialogs`,
and the edge's own counters `edge_forks` (inbound calls forked to the lines), `edge_upstream_auth_failures`
(PBX challenges the edge could not answer, on calls of the lines and their in-dialog requests),
`edge_pike_blocked_requests` (requests `pike` dropped), `edge_digest_blocks` (sources blocked after failed
digests) and `edge_call_cap_refusals`. The names carry Kamailio's prefix; the counters reset when the edge
restarts.

- New account or changed `edge_upstream` row: `uac.reg_refresh`. The edge loads the row again, replaces the
  registration in memory and registers with the new values at the next `uac` timer tick, within 10 seconds.
  When the PBX refuses the edge's credentials, or does not answer, the next attempt comes after
  `reg_retry_interval`, 300 seconds, or at the next `uac.reg_refresh`; a wrong row therefore costs one
  attempt every 5 minutes, not a REGISTER storm.
- Line changes need no call: the edge reads `edge.subscriber` and `edge.line` on every request.
- Stopping an account (before deleting it, before switching it out of edge mode, before deleting its
  `edge_upstream` row) must follow this order:
  1. `update edge.edge_upstream set state = 'disabled'`: its lines stop authenticating and leave the fork
     list at once;
  2. `uac.reg_refresh`: the edge loads the record with the disabled flag and stops refreshing it;
  3. `uac.reg_unregister`: the edge sends `REGISTER` with `Expires: 0` and the PBX drops the contact;
  4. `uac.reg_remove`: the edge forgets the record, and a PBX INVITE for the account gets 404;
  5. delete the rows or switch the mode.
  Deleting a `sip_account` cascades to its edge rows, so the steps must run before that delete. A step that
  fails leaves the row disabled, which is safe: after a restart the edge loads it with the disabled flag and
  does not register it. Switching `credential_mode` away from `edge` has the same effect on the views as
  step 1 (the lab checks it), but the PBX keeps the contact until steps 2 and 3 run. To turn an account back
  on, set `state = 'active'` (and `credential_mode = 'edge'`) and call `uac.reg_refresh`.
- Observed in Kamailio 6.0.9: `uac.reg_unregister` sent no `Expires: 0` for an active record that was loaded
  at start and never refreshed, so steps 2 and 3 belong together. `uac.reg_reload` drops records whose rows
  are gone without unregistering them and registers every remaining account again from scratch, so the edge
  does not reload periodically and does not expose it.

### Role

The database role is created by a database administrator, not by the migrations, after the migrations have
run, as a database superuser: the script sets role attributes such as `NOSUPERUSER` and `NOBYPASSRLS`
that only a superuser may change, so a `CREATEROLE` role is not enough.

```
psql --dbname <hail database> --file deploy/edge-role.sql
psql --dbname <hail database> --command '\password hail_edge'
```

`deploy/edge-role.sql` stops before it changes anything if the views do not exist yet. It creates (or
corrects) `hail_edge`: login, `noinherit`, no other attributes, 40 connections at most, `search_path`
`edge`, `connect` on the database, `usage` on the schema and `select` on `edge.subscriber`, `edge.uacreg`,
`edge.line` and `edge.version` only, never on the base tables. The views read the base tables with the
rights of their owner (the server's database user).

The edge opens 13 sessions at start. The limit of 40 leaves room for a restarted edge while Postgres still
holds the sessions of an edge host that went away without closing them (power loss, hard reset, a firewall
that drops the path). Postgres frees such sessions only when TCP keepalive gives up on them, after two hours
with the default settings, so make it notice dead clients of this role sooner, for example
`alter role hail_edge set tcp_keepalives_idle = 60` together with `tcp_keepalives_interval` and
`tcp_keepalives_count`, or the same settings server-wide.

### Reaching the database

The edge connects to Postgres over TCP as `hail_edge`, with the password of its `pgpass` secret and with
TLS: the image and the unit set `PGSSLMODE=verify-full`. The PostgreSQL of `docs/DEPLOYMENT.md` does not
offer that as shipped: it publishes no port, sits on an internal network (`hail-backend`, `backend` in
compose) and does not turn TLS on, and `scripts/check-deploy.py` keeps those files that way. Nothing in this
repository connects the edge to it, and no such setup has been tested. The database the edge reads must be
the Hail database the server migrates, and the operator has to make it meet these requirements:

- Reachable from the edge host at the host and port of `HAIL_EDGE_DB_URL`, over a private network between
  the two where possible. `listen_addresses` must include the address the edge connects to; changing it
  needs a restart of Postgres.
- TLS on (`ssl = on`), with a server certificate that names the host of `HAIL_EDGE_DB_URL` and is issued by
  the CA in the secret `hail-sip-edge-db-ca`.
- `password_encryption` set to `scram-sha-256` (the default since PostgreSQL 14) when `\password hail_edge`
  runs, so that the role holds a SCRAM verifier.
- `pg_hba.conf` admits `hail_edge` from the edge's address only, over TLS and with `scram-sha-256`, and admits
  no other role from that address. With the edge at `10.0.0.20` (the private address of
  `sip-edge.env.example`) and the database `hail`, these three lines go above every other `host` and
  `hostssl` line:

  ```
  hostssl  hail  hail_edge  10.0.0.20/32  scram-sha-256
  host     all   hail_edge  all           reject
  host     all   all        10.0.0.20/32  reject
  ```

  The first matching line decides. The first line admits the edge; the second refuses `hail_edge` from every
  other address, and from the edge's address without TLS; the third refuses every other role from the edge's address, the
  deployment guide's `hail` superuser included. The `postgres` image ends the `pg_hba.conf` it writes when it
  creates the database with `host all all all scram-sha-256`, so without the last two lines any role could
  sign in with its password from any address that reaches the port. The address in these lines is the one
  Postgres sees the edge connect from; behind Podman's port forwarding that need not be the edge's own
  address (`docs/DEPLOYMENT.md` section 6 shows how to read it). `select pg_reload_conf()` applies the file,
  and `select * from pg_hba_file_rules` lists its lines with their errors: while TLS is off, the first line
  shows `hostssl record cannot match because SSL is disabled`.

## What the configuration does

A request is from the PBX only when it arrives over UDP or TCP 5060 from an address in one of the
`HAIL_EDGE_PBX_SOURCES` blocks; everything else, TLS 5061 from a PBX address included, is a device request.
Device requests from a source address that is blocked after failed digests are dropped silently, then all
device requests are rate limited per source address with `pike` (30 requests per 2-second window) and
dropped above the limit. Every request whose first line or headers contain a NUL byte or a bare CR (a CR not
followed by LF) gets 400, and every such reply is dropped before the transaction layer sees it. Kamailio's
script checks read text only up to a NUL, and Kamailio ends a header line only at LF while a PBX parser such
as pjsip also ends it at a lone CR, so either byte could hide a header from the edge that the PBX then reads;
no later check has to deal with them. Then come the `maxfwd` check (483) and the `sanity` checks: a request
that fails them gets 400 (`sanity` replies nothing itself, `noreply` 1, and does not stop the script,
`autodrop` 0, so the edge logs and answers). After these checks every request over UDP or TCP 5060 from
outside the PBX set gets 403 Forbidden, and an `ACK` is dropped, before the edge looks at a transaction or a
dialog; the edge logs each refusal as `refusing <method> over <transport> from <address>, not a PBX source`,
an in-dialog one (it has a To tag) as `refusing in-dialog <method> ...`. A CANCEL that matches no transaction
gets 481 when it comes over TLS; from the PBX over UDP it is dropped, because a CANCEL can overtake its INVITE
there and the PBX resends it; from outside the PBX set over UDP or TCP it gets that 403 too, whether it matches
a transaction or not. SIP that arrives on the RPC listener is dropped. A reply that belongs to no transaction of
the edge is dropped, so the edge never forwards a reply to the address in a second `Via`.

From a device (any source outside the PBX set):

- Only TLS. Anything else gets 403 from the check above, before any digest, transaction or dialog.
- Credentials: more than one credentials header in total (`Authorization` and `Proxy-Authorization`
  together) gets 400, a digest user name with an `@` gets 403, both before the database is read.
- Failed digests: a wrong password (`auth_check` result -2) and a valid digest of another line than the
  request's To or From user (-8) count against the source address (`htable` `edge_fail`, 5 minutes from
  the first failure, not extended by later ones). At 20 the address is blocked for 10 minutes (`edge_block`):
  its requests are dropped without an answer and the edge logs it once. An unknown user (-3: a deleted
  line, a revoked device, a disabled user, a removed assignment, or a name that never existed) does not
  count: line users are random names the server generates, so guessing them is no practical attack, while
  a revoked phone that keeps retrying behind a shared NAT address must not lock the other phones there
  out. The refusals of the credentials rule above (400, 403), missing credentials and stale nonces do not
  count either.
- Contact: the edge never passes a line's Contact on as written. After the digest check it takes the
  user, host and port of the single Contact URI and writes a new Contact
  `<sip:[<user>@]<host>[:<port>];transport=tls>`, plus the `expires` parameter on a REGISTER. The user part
  and the port may be missing and stay missing. A second Contact header, a comma outside a quoted string
  (two URIs in one header), a URI that is not `sip:` or `sips:`, or a user, host or port with other
  characters gets 400 Bad Contact; the comma test runs on the raw header before Kamailio parses it, so such
  a Contact produces no parser error in the log. Every value the rebuild uses is reset first, so nothing of
  an earlier message in the same worker can leak into it.
  Everything else (`received`, `alias`, display name, `+sip.instance`, `reg-id`, `ob`, other parameters)
  is dropped. On a REGISTER the rebuilt message is what `save` reads (`msg_apply_changes`), so the stored
  `received` is always the one `fix_nated_register` takes from the TLS connection, and the forked branches
  go only to that address over an existing connection. Outside a REGISTER the Contact a line writes ends up
  only in the PBX's request URI, never in a routing decision of the edge (see "Dialogs").
- Database errors: when the digest check cannot read `edge.subscriber` (Postgres down, stalled or
  refusing), a REGISTER or INVITE gets 503 with `Retry-After: 30` instead of a challenge. Kamailio's
  `auth_check` gives the same code for a database error and for a nonce or credentials header it cannot use,
  so the edge checks the same credentials once more against a dummy HA1 without the database: a "wrong
  password" there means the nonce and header were fine and the lookup failed. A wrong password, an unknown
  user, missing credentials and a stale or foreign nonce still get 401 or 407.
- `REGISTER`: digest against `edge.subscriber` (From, To and digest user must be the line), the To and
  From domains must equal `HAIL_EDGE_DOMAIN` in any letter case (otherwise 403), then `save`. A line keeps
  at most two contacts (`registrar` `max_contacts` 2): a REGISTER with a new Contact while the line has two
  first removes the one refreshed least recently, so a phone that moved to another network replaces its old
  contact instead of being refused; a refresh of an existing Contact replaces nothing. `Contact: *` with
  `Expires: 0`, or the Contact with `expires=0`, removes contacts. The contacts live in memory only
  (`usrloc` `db_mode` 0), so a restart of the edge leaves every line unregistered. Granted expiry: 60 to
  600 seconds, 600 by default. The contact goes away when its TLS connection closes (`handle_lost_tcp`),
  the connection is closed when the contact expires (`close_expired_tcp`), and a lookup returns only
  contacts whose connection is up (`lookup_filter_mode` 2). TCP keepalive probes every 10 s after 30 s idle.
- `INVITE`: digest against `edge.subscriber` (407 without valid credentials). The request URI must be in
  `HAIL_EDGE_DOMAIN` or in the account's domain, anything else gets 403. The edge rewrites the request URI to
  `sip:<number>@<account domain>`, the From header to `<sip:<username>@<account domain>>` without a display
  name, removes `P-Asserted-Identity`,
  `P-Preferred-Identity`, `Remote-Party-ID`, `Diversion`, `History-Info`, `Referred-By`,
  `P-Called-Party-ID`, `Identity`, `P-Charging-Vector`, `Replaces`, `Join`, `Target-Dialog`, the line's own
  `Authorization` and `Proxy-Authorization`, any preloaded `Route` and any `Record-Route` the line added,
  sends the call to
  `auth_proxy` and answers the PBX's 401 or 407 once with `uac_auth` from the account's `auth_ha1`. The
  original From stays in the edge's dialog memory (`uac` `restore_mode` auto with `restore_dlg` 1), not in a
  `vsf` parameter of the `Record-Route`, which the PBX could decode: it comes back in the replies to the line
  and in the PBX's in-dialog requests (their To), and the line's in-dialog requests carry the account's From
  without display name (see "Dialogs"). When
  the PBX challenges again, or the challenge cannot be answered, the line gets 502 Bad Gateway: the PBX's
  realm and challenge never reach a device, and the edge counts and logs the failure. The same holds for a
  401 or 407 the PBX answers to an in-dialog request of a line. `Privacy` is passed on.
- Calls per account: at most 8 calls of one account go through the edge at once, inbound and outbound
  together (a `dialog` profile keyed by the account); the next one gets 486 Busy Here and the edge logs it. A
  call holds its slot until its `BYE` or its final reply passes the edge, from either side, whatever the PBX
  does to the edge's `Record-Route`. A `BYE` frees the slot when the edge accepts it, before the relay to the
  other side has succeeded: a line's `BYE` that never reaches the PBX has freed it all the same. A `BYE` in an
  early dialog (before the 2xx) frees nothing; the slot goes only with the final answer to the INVITE. Because
  `Replaces` and `Join` are removed, a phone cannot take over or join a call with an INVITE; transfer works with
  REFER.
- Other methods outside a dialog get 405; `OPTIONS` to the edge itself gets 200.

From the PBX (a source in the set):

- `INVITE` to `sip:<l_uuid>@...`: `uac_reg_lookup` must know the `l_uuid`, otherwise 404; an account at its
  call cap gets 486. The edge reads the account's lines from `edge.line` and forks to every one that is
  registered, in parallel; when one line answers, the others get `CANCEL`. No line or no registered line:
  480 at once. Branches only reuse the line's existing TLS connection (`set_forward_no_connect`); a branch
  that cannot be sent ends as 480, and when no branch at all can be sent the edge answers 480 itself
  (`t_set_disable_internal_reply`, so `tm` does not send its own 477). A call has at most 30 branches
  (`max_branches` 30, the highest value Kamailio accepts): one per line of the account and one more for every
  further contact of a registered line. When the lines do not fit, or the lines and contacts fill all 30, the
  edge logs a warning with the account id and goes on with the branches it has (see "Known limits").
- `OPTIONS` gets 200, other methods 405.

Dialogs. Every call the edge relays, in either direction, is tracked by the `dialog` module (in memory only, 6
hours at most). The edge keeps both hops of the call in the dialog and takes neither from message content:

- PBX hop: for a call from a line the account's `auth_proxy`, for a call from the PBX
  `sip:<source address>:<source port>;transport=<transport>` of the PBX's INVITE. It is set once; nothing a
  line sends changes it.
- Line hop: `sip:<source address>:<source port>;transport=tls`, the TLS connection the line's authenticated
  INVITE came from (call from a line) or the one the answering line's first 2xx came from (call from the
  PBX). It moves to the connection of every later in-dialog request and 2xx the line sends, so a phone that
  reconnects during a call keeps it.

An in-dialog request (it has a To tag) must belong to one of these dialogs: the dialog is found by Call-ID and
both tags. A `Route` is not required; the edge removes its own entries when it recognises them (`loose_route`),
and a PBX that rewrites the edge's `Record-Route` entry or drops it is still tracked: its `ACK`, re-`INVITE` and
`BYE` change the dialog like those of the line. Asterisk with `rewrite_contact=yes` replaces the host and port
of the entry next to it with the source address of the edge's packets, `sip:<edge IP>:5060`, keeping its
parameters, so the route set of the call names the edge by its raw address instead of `HAIL_EDGE_PUBLIC_ADDR`.
`rr`'s socket mismatch warning is off (`enable_socket_mismatch_warning` 0) because such requests carry the edge's
raw address in `Route` while it advertises its name, and the next hop comes from the dialog anyway. A request
changes the dialog (its state, timer, contacts and the slot of the call cap) only after every check of its
side has passed, so a refused request leaves the dialog as it was. Outside every dialog of the edge a request
gets 481 and is not relayed; an `ACK` there is dropped, unless it is the `ACK` of a negative final reply, which
`tm` absorbs. The next hop is always the one the dialog stores. One from the PBX goes to the line hop over
the existing connection, whatever its request URI says (an `alias` parameter in it means nothing to the edge);
before the line hop exists it gets 403. One from a device must come over TLS and be `ACK`, `BYE`, `INFO`,
`UPDATE`, `PRACK`, `REFER`, `NOTIFY` or a re-`INVITE` (anything else, `MESSAGE` included, gets 403); it always
goes to the PBX hop, whatever its request URI, `maddr`, port, `transport` or remaining `Route` headers say, so
a line cannot make the edge send to another port or host. The edge removes the same headers as from an initial
INVITE plus any `Record-Route` (`Route` stays, it belongs to the dialog) and rebuilds the Contact of every such
request and of every 1xx and 2xx reply a line sends the same way as above (an unusable Contact gets 400 on a
request; on a reply it becomes `<sip:<source>:<port>;transport=tls>`).

Record-Route towards the PBX: when the edge sends a call from the PBX to the lines it keeps the
`Record-Route` headers of that INVITE as sent (its own two and any the PBX side added) in the dialog, and it
replaces the `Record-Route` headers of every 1xx and 2xx a line answers with exactly that set, in the same
order; from a line's other replies it removes them. A line therefore cannot add or change an entry of the
PBX's route set, and the PBX's later requests always come back through the edge. Should that set be missing,
the reply goes on without `Record-Route` and with the edge itself as Contact, and the edge logs an error.

In the in-dialog requests of a line's own call the edge writes the account's From URI and drops the display
name (`uac` through the dialog module's callbacks); in a call from the PBX it passes the From on as the line
wrote it. A request of the line that these callbacks do not see keeps the From the line wrote: one that reaches
a dialog the edge has already ended (a `BYE` that crosses the PBX's `BYE`, anything sent after the call ended),
a `BYE` in an early dialog, and a request other than `ACK` and `BYE` between the 2xx and its `ACK`. The dialog
is bound by its tags, not by the From, and a line that writes its own `vsf` parameter into a `Route` can still
change the URI `uac` writes, so the PBX must not rely on the From of in-dialog requests. An `ACK` for a negative
final reply is absorbed by the edge's `tm`, which acknowledges that reply hop by hop itself. Media and SDP are
not touched: RTP flows between the phone and the PBX.

RPC: HTTP is answered only on the RPC listener; on the SIP listeners over TCP and TLS the first HTTP request
gets 403 and the edge closes the connection (without a log line above debug level), and over UDP it gets no
answer at all. On the RPC listener the bearer token comes first (401 without it), then the edge builds the
RPC command itself from the checked method, parameter and `id`, so no other RPC method can be reached. Keep
the listener on a private address that only the Hail server can reach all the same: the token is the only
credential, and it travels in plain HTTP.

## Running it

In the interop lab: `scripts/edge-tests.sh` (see `interop/README.md`, "Edge lab").

On a host (Podman Quadlet, rootless, host network, the address the PBX registers and sends to must be
the host's own public address with no NAT in front):

1. Run the server migrations, then create the role and give the database the access of "Reaching the
   database" (both above).
2. Create the secrets from standard input (`podman secret create <name> -`), so that no copy stays in a file,
   in the shell history or in a process list. `\password hail_edge` asked for the database password; type it
   again at `read -rs` (a `:` or `\` in it is written `\:` or `\\` in the `pgpass` line, with the host, port
   and database of `HAIL_EDGE_DB_URL`). The RPC token never leaves Podman; the Hail server gets the same
   secret. The private key file is overwritten and removed once Podman holds it; the certificates and CA lists
   are public and may stay.

   ```
   read -rs HAIL_EDGE_DB_PASSWORD
   printf 'db.example.com:5432:hail:hail_edge:%s\n' "$HAIL_EDGE_DB_PASSWORD" | podman secret create hail-sip-edge-pgpass -
   unset HAIL_EDGE_DB_PASSWORD
   openssl rand -hex 32 | podman secret create hail-sip-edge-rpc-token -
   podman secret create hail-sip-edge-tls-key - < edge-key.pem && shred --remove edge-key.pem
   podman secret create hail-sip-edge-tls-cert - < edge-cert.pem
   podman secret create hail-sip-edge-db-ca - < db-ca.pem
   podman secret create hail-sip-edge-upstream-ca - < upstream-ca.pem
   ```

   `hail-sip-edge-db-ca` is the CA of the Postgres server certificate, `hail-sip-edge-upstream-ca` the CA
   list for upstream TLS (unused while the upstream is UDP only, but loaded at start: at least one
   certificate). `printf` is a shell builtin, so the password is in no process's arguments. `shred` cannot
   promise to overwrite a file on a copy-on-write, journaling or flash file system; write the key to a tmpfs
   such as `$XDG_RUNTIME_DIR` in the first place so that it never reaches a disk. Podman's default `file`
   secret driver keeps the values unencrypted in the user's container storage, readable by that user only:
   that is the one copy left.
3. Copy `deploy/quadlet/sip-edge/sip-edge.env.example` to `~/.config/hail/sip-edge.env` and fill it in;
   the database host must match the Postgres certificate, because the unit uses `PGSSLMODE=verify-full`. The
   file holds no secret, and `scripts/check-deploy.py` refuses a key that looks like one in the example and a
   password in the database URL.
4. Copy `deploy/quadlet/sip-edge/hail-sip-edge.container` to `~/.config/containers/systemd/`, set the image,
   then `systemctl --user daemon-reload` and `systemctl --user start hail-sip-edge`. The unit's `[Install]`
   section starts it at boot from then on.
5. Firewall: 5060 (UDP and TCP) open to the PBX addresses only, 5061 (TCP) open to everyone with a limit of
   new connections per source, the RPC port to the Hail server only, and the Postgres port open to the edge
   host only.

Health: the unit's health command (`python3 -I /usr/local/lib/hail-edge/healthcheck.py`, also used by the lab)
opens a TLS connection to port 5061 on `HAIL_EDGE_LISTEN_IP` (brackets around an IPv6 address removed, and
the loopback address of the same family when that is `0.0.0.0` or `[::]`),
sends `OPTIONS` to `HAIL_EDGE_DOMAIN` and counts only a `200` as healthy, so SIP workers that hang show as
unhealthy, not only a closed port. Podman reports the state (`podman healthcheck run hail-sip-edge`,
`podman ps`); the unit has no `HealthOnFailure`, so nothing restarts the edge because of it.

Certificate renewal means replacing `hail-sip-edge-tls-cert` and `hail-sip-edge-tls-key` and restarting
the unit; the same holds for a new RPC token (`hail-sip-edge-rpc-token`), because Podman copies a secret
into the container when it starts, and the server needs the new value at the same time.

## Known limits

- Digest replay: nonces live 300 seconds and nonce counts are not checked, so a captured `Authorization`
  header could be replayed within that window. Capturing one needs a break of the device TLS.
- Connections: at most 512 TLS connections per edge (`tls_max_connections`), so at most 512 connected
  phones, and 640 connections in all (`tcp_max_connections`, TLS included). The other 128 serve the PBX over
  TCP and the RPC listener only while the firewall keeps 5060/TCP closed to everyone but the PBX (step 5
  above); otherwise anyone can take them. One source address may hold at most `HAIL_EDGE_MAX_CONNECTIONS_PER_IP`
  connections, 64 by default (`tcp_accept_iplimit`; Kamailio closes the next one before the TLS handshake and
  logs a `CRITICAL` line for each). That cap trades against NAT: a corporate or carrier-grade NAT address with
  more Hail phones behind it than the cap needs a higher value (0 removes the cap; Kamailio's own default is
  1024). Many addresses together can still take every TLS slot, so a firewall limit of new connections per
  source on 5061 stays necessary. An idle TLS connection takes about 60 KB of the 64 MB shared memory, so 512
  take about half; raising the caps needs a larger `-m` as well. `pike` counts requests, not connections: 30
  per 2-second window per source address (`sampling_time_unit` 2, `reqs_density_per_unit` 30,
  `remove_latency` 120). The lab checks the per-address cap; the rest of this item was measured by hand in the
  lab image and is not checked by `edge-tests.sh`: the 512 and 640 caps, the memory per connection, a
  connection that never sends SIP being closed after about 30 seconds, and a connection that sent one SIP
  message, even an unauthenticated `OPTIONS`, staying until 660 seconds pass without traffic
  (`tcp_connection_lifetime`).
- Database: a request whose digest has to be checked while Postgres hangs takes about 9 seconds before its
  503 (12 in a worker whose connection already broke; "Database timeouts" above), and the SIP worker does
  nothing else meanwhile, so a hanging database slows every TLS client; with 4 workers a few such requests
  keep them all busy. After a Postgres restart the first query of each Kamailio process fails once
  (`retries` 0), so a few REGISTERs or INVITEs get 503.
- The Hail client (the `hail-sip` crate) retries a registration only after network errors and timeouts; a
  503 with `Retry-After` is final for it today, so a line that hits a database error stays failed until the
  app registers again. Retrying on 5xx with `Retry-After` is a follow-up in the client core.
- The PBX is trusted by its source address, and only on UDP and TCP 5060. Over UDP that address can be
  spoofed: a spoofed INVITE for a known account id can ring that account's phones (nothing is relayed
  upstream). Use a private network between PBX and edge where possible.
- The PBX leg works over UDP only. In-dialog requests from a phone go to the PBX hop stored when the dialog
  was created, and for a call from the PBX that hop is the source address and port of the PBX's INVITE.
  Over TCP that port is the PBX's ephemeral client port, so the phone's BYE or re-INVITE reaches the PBX only
  while that connection is open, and over TLS the PBX would not even be recognised (TLS 5061 is always a
  device). `edge_upstream.transport` therefore takes `udp` only, enforced by the database; TLS to the PBX is
  a later slice, together with the host name check below. The edge does
  not update the hop from a PBX's later Record-Route or Contact, and `Route` headers a phone adds beyond the
  edge's own are passed on to that hop: a PBX that proxies on `Route` must not trust them.
- Shared source addresses. The per-address limits (64 connections, `pike`, the digest block) see a NAT
  address, not a phone. Behind a carrier-grade or office NAT many phones share them: one phone with a wrong
  password that keeps retrying can get the whole address blocked for 10 minutes (a revoked or deleted line
  cannot, unknown users do not count), and a busy office can hit `pike`. A proxy or load balancer in front of the edge would put every phone behind one address and
  must not be used.
- The call cap of 8 per account is checked and then counted, not in one step, so requests of one account
  that arrive at the same moment in different workers can pass it by a few; requests on one TLS connection
  are handled one after the other and cannot. The contact cap of two per line can likewise refuse (503) one
  of two REGISTERs of the same line that arrive at the same moment from different connections; the phone's
  next attempt gets through.
- Revoking a device, disabling its user or removing the assignment stops new registrations and calls at
  once, but the contacts the line already holds stay until they expire (at most 600 s, or until the TLS
  connection closes) and its calls go on; the server slice that removes them through the RPC is not built.
- A line stays valid after the app signs out, after the server detects the reuse of a refresh token and
  after a password change or reset: these end the device's sessions, but its `device` row stays `active`,
  and the views look only at the device, its user, the assignment and the account. Revoking the device (in
  the console, or by signing the user out everywhere, which revokes every device of the user) is the way to
  cut a line off. The server slice SRV-E3 will tie line credentials to the device lifecycle.
- A call from the PBX has at most 30 branches (`max_branches` 30, the highest value Kamailio accepts, against
  its default of 12): one per line of the account, registered or not, plus one for every further contact of
  a registered line. So 30 lines with one contact each fit, but only 15 lines that hold two contacts each.
  Lines past the 30th in `line_user` order are not called at all, even when earlier lines are not
  registered, and contacts past the limit are not added; the edge logs a warning with the account id when it
  leaves lines out or fills every branch, but cannot tell whether a contact was actually left out in the
  second case. A shared extension assigned to a group with more devices than that loses calls on the extra
  ones. Every `tm` transaction reserves room for all 30 branches in shared memory.
- A phone that declines an incoming call with 603 Decline, or any other 6xx, ends it for every line of the
  account, not only for itself: RFC 3261 section 16.7 makes a forking proxy cancel its other branches on a
  6xx and pass the 6xx on, and Kamailio's `tm` does. A phone that should only stop its own ringing answers 486
  Busy Here or 480; the PBX then gets the best final answer once every branch has ended, or the 200 of a
  line that answers.
- In-dialog requests from a phone are bound to their dialog by Call-ID and both tags only, not to the line
  or its connection. A line that was a party to a call keeps control of it after it is revoked or deleted,
  until the call or the dialog (6 hours) ends, and any TLS client that learned the three values could end or
  change the call over TLS and would get the PBX's later requests of it, because the line hop moves to the
  connection of every in-dialog request; on UDP and TCP 5060 only the PBX set reaches a dialog. The values are
  random; only the two parties and the edge-to-PBX leg see them.
- A call from the PBX has no line hop before a line answers with a 2xx, so the PBX's requests in the early
  dialog (`PRACK` for a reliable provisional reply, `UPDATE`) get 403.
- Headers that the edge does not remove reach the PBX as the phone wrote them, among them `Privacy`,
  `Call-Info`, `Alert-Info` and any `X-` header; the PBX must not trust them.
- The edge stores and forwards only the rebuilt Contact, so a phone sees no `+sip.instance`, `reg-id` or
  `ob` in the REGISTER's 200 and gets no RFC 5626 outbound behaviour; a REGISTER with more than one Contact
  gets 400.
- The RPC token is the only credential of the RPC listener and travels in plain HTTP on the private
  network; whoever reads it there can refresh, unregister and remove the account registrations and read
  their state.
- Upstream TLS is not used yet (`transport` is `udp` only). For the later slice that enables it: the TLS
  client section verifies the chain of the PBX's certificate against `/run/secrets/upstream_ca` but not its
  host name (Kamailio's TLS client does not). Any certificate that file's CAs issued, for any name,
  is accepted, so on a path an attacker controls, a server with such a certificate can pose as the PBX,
  receive the edge's REGISTER and answer challenges; the HA1 itself is never sent, but the digest responses
  it computes are. Keep that file to the CA of the provider alone, never a public bundle.
- Digest is MD5 only, on both sides (`auth_db` with stored HA1 for the lines, `uac` HA1 for the PBX): no
  SHA-256 digest (RFC 8760). The HA1 values in the database are as good as passwords for their realm.
- Media is not anchored: RTP flows between the phone and the PBX directly, the SDP passes the edge
  unchanged, so the PBX must reach the phone's media addresses (or the phone use TURN) as without the edge.
- The container runs as root inside its user namespace (rootless Podman, all capabilities dropped,
  read-only root file system, `no-new-privileges`): `Containerfile` sets no `USER`, and the image's `kamailio`
  user is not used. It stays root for now because the interop lab mounts the edge's secrets as files only the
  container's root can read, and the unit's Podman secrets carry no `uid`, so they belong to root as well. A
  fixed non-root user needs `USER` in `Containerfile`, `uid=` and `gid=` on every `Secret=` of the unit and
  the lab's mounts, changed together. `scripts/check-deploy.py` lists the unit as an exception to its non-root
  rule with this reason, and fails once the exception is no longer needed.
- The upstream image declares `VOLUME /etc/kamailio`, which `ReadOnly=true` alone would leave writable, as
  an anonymous volume. The unit mounts an empty read-only tmpfs there (`Tmpfs=/etc/kamailio:ro`, checked by
  `scripts/check-deploy.py`); `/etc/hail-edge` is part of the read-only image. The writable places left are
  the tmpfs mounts Podman adds to a read-only container (`/dev`, `/dev/shm`, `/run`, `/tmp`, where `run_dir`
  points, and `/var/tmp`). The lab's compose service has no such tmpfs.
- After a call is answered, the edge relays the answering phone's 200 retransmissions for 32 seconds (the
  `tm` wait timer, `wt_timer`); a PBX whose ACK is lost for longer than that never sees another 200, and the
  phone ends the call. Every finished transaction stays in memory for the same 32 seconds.
- Dialogs live at most 6 hours; after that, in-dialog requests of the call get 481 at the edge.
- Dialogs live in memory only. A restart or crash of the edge loses them: calls in progress cannot be ended
  or changed through the edge (their BYE, re-INVITE and UPDATE get 481) until the PBX's session timers or
  the far end end them. Plan restarts, including certificate renewal, for quiet periods.
- Single instance, contacts in memory: a restart also drops every line contact. The phones' TLS connections
  close with it and they register again when they reconnect, so a line is unreachable for up to about a
  minute after a restart; the upstream registrations are sent again within 10 seconds of the start.
- `hail_edge` keeps the `TEMPORARY` privilege every role gets from `PUBLIC` on the database.
- The upstream Contact uses `HAIL_EDGE_PUBLIC_ADDR:5060` (UDP) unless the row sets `contact_addr`; the
  database accepts only a host with an optional port and `;transport=udp` or no transport there.

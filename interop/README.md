# Hail interop lab

Three SIP servers in Podman containers for testing the Hail client against standard PBXs, plus
SIPp and a baresip far end. Everything is for testing only: passwords are obvious, certificates are
generated locally and never committed.

## Requirements

- Podman with a compose provider (`podman compose`; the lab is tested with `docker-compose` v5 as the
  provider, `podman-compose` is not tested). Docker itself is not used.
- `openssl` and `bash` on the host.
- On Apple silicon the FreeSWITCH and Kamailio images are `linux/amd64` only and run under emulation.
  FreeSWITCH took from about 20 seconds to about 4 minutes to become ready there; `up` waits up to
  `INTEROP_WAIT_SECONDS` (default 420). Native start on x86-64 Linux: not measured.

## Usage

```
interop/run.sh up              # certificates, Asterisk, FreeSWITCH, Kamailio; waits until healthy
interop/run.sh status
interop/run.sh register-test   # SIPp registers 1001 over TLS on each PBX; non-zero exit on any failure
interop/run.sh relay-test      # Kamailio must answer 403 to an in-dialog BYE routed to a foreign host
interop/run.sh logs asterisk   # also freeswitch, kamailio, baresip; extra args go to compose logs (-f, --tail 50)
interop/run.sh down            # stops all services, including optional profiles, and removes volumes
```

`register-test` prints a table. `TLS-CERT` checks that the server certificate chains to the lab CA and
matches the host name (`<pbx>.lab`); `REGISTER` is the SIPp digest registration over TLS followed by
an unregistration. On a failure the SIPp error log and the SIP responses seen are printed first.
`register-test` and `relay-test` never regenerate certificates: with missing or expired certificates
they ask for `run.sh up`. `up` regenerates certificates that expire within seven days and recreates the
containers in that case.

## Ports

All published on `127.0.0.1` only. The same port numbers are used inside the lab network.

| PBX | Host name | TLS | UDP and TCP | RTP (UDP) |
|---|---|---|---|---|
| Asterisk 22 (PJSIP) | `asterisk.lab` | 5061 | 5060 | 20000-20099 |
| FreeSWITCH 1.10 | `freeswitch.lab` | 5062 | 5160 | 20100-20199 |
| Kamailio 6.0 (registrar) | `kamailio.lab` | 5063 | 5260 | not used (no media) |

Inside the compose network the names `asterisk.lab`, `freeswitch.lab`, `kamailio.lab`, `sipp.lab` and
`baresip.lab` resolve. From the host use `localhost` with the ports above; the server certificates carry
`localhost` and `127.0.0.1` in their SAN.

## Users

| User | Password |
|---|---|
| 1001 | `test-1001` |
| 1002 | `test-1002` |
| 1003 | `test-1003` |
| 1004 | `test-1004` |
| 1005 | `test-1005` |
| 1006 | none |

User 1004 is the SRTP-only far end of the interop suite: Asterisk offers it `RTP/SAVP` (the endpoint has
`media_encryption_optimistic=no`) and FreeSWITCH bridges calls to it with `rtp_secure_media=true`.
User 1005 is the far end of the hold scenario of the interop suite: its Asterisk endpoint has
`moh_passthrough=yes`, so a hold re-INVITE of the other party reaches it as `a=sendonly`. The option is
not in the shared endpoint template, because it changes what Asterisk does on every hold and breaks the
Asterisk transfer tests of `scripts/sip-lab-tests.sh` (verified: with it on the template, two of them fail).
User 1006 is the SIPp peer of the end-to-end slice (T2): it never registers and has no password; its AOR holds the static contact `sip:sipp.lab:5070` (UDP), so a call to 1006 goes to the SIPp container started by the slice.
Users 1001 to 1003 take plain RTP and optimistic SDES.

Digest authentication on all three PBXs (realm `<pbx>.lab`). Asterisk and FreeSWITCH route 1000-1009
to registered users; Kamailio does `lookup("location")` for registered users and nothing else.
Asterisk and FreeSWITCH also have: `9196` echo, `9197` 1004 Hz tone, `9198` answers and waits.
Up to 50 contacts per user are kept (Asterisk replaces the oldest).

## Certificates

`certs/gen.sh` writes to `interop/.generated/` (git-ignored) and is a no-op while the files are valid for
more than seven days; `--force` regenerates, `--check` only tests validity. Give clients
`interop/.generated/ca.pem`. Per-PBX files are in `interop/.generated/<pbx>/`; private keys are mode 0600,
which works because every container runs its server as root. The `sipp` directory holds the SIPp client
certificate.

Server-side `verify_client=no` (Asterisk), `tls-verify-policy none` (FreeSWITCH) and
`[server:default] verify_certificate = no` (Kamailio) only switch off client-certificate checks;
clients do not present certificates. Outgoing TLS verification is on where it exists (Asterisk
`verify_server=yes`, Kamailio `[client:default] verify_certificate = yes`).

## TLS, SRTP and NAT settings

- TLS 1.2 or newer, configured on all three.
- SDES-SRTP is allowed, never required. Verified by a run: Asterisk answers `RTP/AVP` offers with
  `a=crypto` and `RTP/SAVP` offers with SDES; FreeSWITCH answers `RTP/SAVP` offers with SDES. Verified
  by a run: FreeSWITCH rejects `a=crypto` inside an `RTP/AVP` media line (answer `m=audio 0`), so clients
  must use `RTP/SAVP` for SRTP there (baresip `mediaenc=srtp-mand`; `mediaenc=srtp` works on Asterisk
  only). Verified by the interop suite: Asterisk offers `RTP/AVP` with `a=crypto` optimistically to users
  1001 to 1003 and `RTP/SAVP` to 1004; FreeSWITCH offers `RTP/SAVP` with SDES to 1004 and plain RTP to
  the others; hail-cli with `srtp: optional` offers `a=crypto` inside `RTP/AVP`, which FreeSWITCH
  rejects with 488, so the suite uses `srtp: off` for plain calls and `srtp: required` for SRTP.
- Hold: the Asterisk endpoint of user 1005 has `moh_passthrough=yes`, so a hold re-INVITE of the other
  party reaches it as `a=sendonly`; without it Asterisk plays music on hold and the far end sees nothing.
- SIP traces for the suite: Asterisk `debug=yes` in `pjsip.conf`, FreeSWITCH `sip-trace` in the profile
  with the console level mapped into `logfile.conf.xml`, Kamailio `xlog` of every received message. They
  all end up in the container log, which the compose file pins to the `k8s-file` log driver for the
  three PBXs, so `podman logs` does not depend on the default driver of the host (journald rate limits
  would lose trace lines). The logs hold the SDES keys of the test calls; the suite removes them
  before it saves a log.
- NAT-friendly settings are configured, not verified in a NAT scenario: Asterisk `rtp_symmetric`,
  `force_rport`, `rewrite_contact`, `direct_media=no`; FreeSWITCH `NDLB-force-rport` and
  `aggressive-nat-detection`; Kamailio `force_rport` and contact aliases (`add_contact_alias`,
  `handle_ruri_alias`), so calls reach clients over their registration connection (verified between
  two baresip instances on the lab network).
- In-dialog requests relayed by Kamailio must go to `*.lab`, `localhost` or an RFC 1918 address;
  anything else gets 403 (`relay-test`).
- DTMF is verified for the Hail SIP engine: RFC 4733 events and SIP INFO, in both directions, against
  scripted peers in the `hail-sip` unit tests and against Asterisk (echo `9196`) and a SIPp far end in
  `scripts/sip-lab-tests.sh`. In-band DTMF is not supported. Codecs (PCMU, PCMA, G.722; Opus on
  FreeSWITCH) are configured, not verified.

## SIPp

The `sipp` image is built from the SIPp 3.8.0 release (`sipp/Containerfile`), checked against a pinned
SHA-256. The Debian package (3.7.3) fails TLS handshakes against these servers, so it is not used.

Scenarios in `sipp/`:

- `register.xml`: REGISTER, 401, REGISTER with digest, 200, then the same two-step unregistration
  (`Expires: 0`). Users from `users.csv` (first line is used with `-m 1`).
- `call.xml`: INVITE with digest (401 or 407), 200, ACK, three seconds, BYE.
- `relay.xml`: BYE with a forged To tag, a Route to the target and a request URI on 192.0.2.1; expects 403.
- `run-scenario.sh`: wrapper that prints the SIPp error log and responses when a scenario fails.

Run a scenario by hand (the lab must be up):

```
podman compose -f interop/compose.yaml --profile tools run --rm sipp asterisk.lab:5061 \
  -sf /scenarios/call.xml -inf /scenarios/users.csv -key domain asterisk.lab -s 9196 -m 1 \
  -t l1 -tls_ca /certs/ca.pem -tls_cert /certs/client/cert.pem -tls_key /certs/client/key.pem
```

The domain is passed with `-key domain` and the dialled number with `-s`.

## baresip far end

`baresip/Containerfile` builds baresip and libre v4.13.0 from source archives checked against pinned
SHA-256 values. `baresip/accounts` registers user 1003 on all three PBXs over TLS with server
verification (`/certs/ca.pem`), auto-answer on, audio from `ausine` (440 Hz) and written to
`/tmp/baresip-rx.wav`. The control TCP port is 4444 inside the network (`ctrl_tcp`); `menu` and
`debug_cmd` are loaded.

```
podman compose -f interop/compose.yaml --profile baresip up -d baresip
interop/run.sh logs baresip
```

The interop suite does not use this container: it starts its own baresip per scenario with
`baresip/interop.config` (received audio in `/rx`, commands on stdin, SIP trace on) and one account on one
PBX, so the compose container must not run next to it.

One-off calls from another user: mount your own `config` and `accounts` over `/etc/baresip` and run
`baresip -e "/dial sip:1003@asterisk.lab" -t 15` in the lab network (`hail-interop_lab`).

## Interop suite (T1)

`hail-cli` against each PBX, with a baresip far end, one test per PBX and scenario.

```
scripts/interop-tests.sh              # up, run, logs, down; the lab lock is held for the whole run
scripts/interop-tests.sh up           # certificates, the three PBXs, the far end image, the Linux build image
scripts/interop-tests.sh run [filter] # build hail-cli for Linux, run the suite, write the report; filter example: asterisk::register
scripts/interop-tests.sh logs         # PBX logs into the report directory, SDES keys removed
scripts/interop-tests.sh down         # removes only what 'up' created
```

The lab lock is the one of `scripts/sip-lab-tests.sh` (`scripts/lab-lock.sh`), so the two scripts never
run together. The compose `baresip` container must not run during the suite: it registers 1003 too and
would answer for it (`run` refuses to start). The suite needs Podman, a Rust toolchain on the host (the
test harness is `crates/hail-cli/tests/interop/`, run with `cargo test -p hail-cli --test interop --
--ignored`) and Python 3.

How it works. The harness runs on the host. For each scenario it starts `hail-cli run` in a container on
the lab network (a Linux build from the builder container, mounted from the build cache volume) and talks
JSON lines to it through `podman run --interactive`. The far end is a baresip container per scenario
(`baresip/interop.config`, a SIP trace, commands on its stdin, received audio in `/rx`). Every
`hail-cli` instance gets its own mode 700 audio directory with `source.wav` (a tone) and `--audio
files:DIR`. The PBX log (`podman logs`) is read for the SIP messages of the scenario.

| Scenario | What has to be true |
|---|---|
| `register` | `hail-cli` registers over TLS (account `registered`); a second instance without the lab CA does not (account `failed`, and the PBX trace holds no REGISTER for its user) |
| `outbound_call` | `hail-cli` calls the far end; both are established; each side's recorded audio carries the other side's tone (`hail-cli` 1000 Hz, far end 440 Hz); hang up ends the far end |
| `inbound_call` | the far end calls `hail-cli`; answered; tones both ways; the far end hangs up and the call ends in `hail-cli` |
| `hold_resume` | after `call_hold` the call is `held` and the far end gets a re-INVITE with `sendonly` or `inactive`; after `call_resume` the call is `live`, the far end gets `sendrecv`; `hail-cli` hears nothing while the call is held; after the resume the audio received after that moment carries the far end's tone at `hail-cli` and `hail-cli`'s tone at the far end (user 1005 is the far end) |
| `dtmf_rfc4733` | the digits `1*5#D` sent with `call_dtmf` arrive at the far end in order; the report notes how the far end got them (RFC 4733 or SIP INFO) |
| `dtmf_sip_info`, `dtmf_inband` | skipped on every PBX, see below |
| `blind_transfer` | `call_transfer_blind` to a second `hail-cli` (1002): the PBX sees a REFER, 1002 receives a call and answers, the original leg of the first `hail-cli` ends, 1002 hears the far end and the far end hears 1002 (1500 Hz) |
| `attended_transfer` | consultation call to 1002 (answered), then `call_transfer_complete`: the REFER carries `Replaces=`, the first `hail-cli` ends both calls, 1002 hears the far end, the far end hears 1002 |
| `srtp_sdes` | account `srtp: required` calls the SRTP-only far end (user 1004, baresip `mediaenc=srtp-mand`); the call connects and carries audio; every audio SDP seen by the PBX and by the far end has `a=crypto`, with an offer and an answer on each leg (legs are told apart by Call-ID: two on Asterisk and FreeSWITCH, one on Kamailio) |

What a scenario means on Kamailio. Kamailio is a registrar and proxy and does not touch media or SDP:
the dialog runs end to end between the two user agents, so there is one leg and the PBX trace has one
offer and one answer. Hold, DTMF, SRTP and the transfers are therefore tested between the endpoints
(a REFER is relayed to the far end, which makes the new call itself). On Asterisk and FreeSWITCH
(back-to-back user agents) each call has two legs; a transfer is done by the PBX or by the far end,
and the suite checks the result at the endpoints, not who did it.

Matrix observed on 2026-12-12 (Apple silicon, arm64 containers, FreeSWITCH and Kamailio under qemu
emulation; the last of two full runs of `scripts/interop-tests.sh`, the first with the FreeSWITCH
`proxy-hold` experiment below; 22 pass, 0 fail, 8 skip):

| scenario | asterisk | freeswitch | kamailio |
|---|---|---|---|
| register | pass | pass | pass |
| outbound_call | pass | pass | pass |
| inbound_call | pass | pass | pass |
| hold_resume | pass | skip | pass |
| dtmf_rfc4733 | pass | pass (far end got SIP INFO) | pass |
| dtmf_sip_info | skip | skip | skip |
| dtmf_inband | skip | skip | skip |
| blind_transfer | pass | pass | pass |
| attended_transfer | pass | pass | skip |
| srtp_sdes | pass | pass | pass |

Findings behind the skips and notes:

- Asterisk does hold, REFER and REFER with Replaces itself (back-to-back): the far end sees a re-INVITE
  after a transfer, never a REFER. Hold reaches the far end only with `moh_passthrough=yes` on the far end's endpoint (1005).
- FreeSWITCH keeps a hold on the holder's leg by default (it answers `sendonly` with `recvonly`) and sends
  nothing to the far end, so `hold_resume` fails there (observed). With `proxy-hold=true` in the profile
  the hold re-INVITE reaches the far end and `hold_resume` passes, but then the attended transfer
  fails: the far end stays held and the transfer target hears nothing (observed on 2026-12-12, and
  `proxy-hold=false` passes it again). One profile cannot do both, so `hold_resume` is skipped on
  FreeSWITCH; a second profile with `proxy-hold` on its own port would remove the skip (question for the
  coordinator). FreeSWITCH also delivers the RFC 4733 digits of `hail-cli` to baresip as SIP INFO:
  the bridged leg ends up on Opus and baresip's answer has no `telephone-event`. The DTMF record says
  which carrier the far end saw.
- Kamailio relays the REFER and the far end makes the new call. With `Replaces` the target `hail-cli`
  drops the replaced call and answers the new INVITE 486 Busy Here (see `docs/ROADMAP.md`, T1-open).

Not asserted: the call state of `hail-cli` has no field for the media encryption (`diagnostics.stats` is
empty until C18), so the SRTP scenario cannot check that the state says so; DTMF from the far end to
`hail-cli`, because `hail-cli` shows no received digits; media after a transfer is checked from the far
end and the target only.

Skipped scenarios (always reported, with the reason, never left out):

- `dtmf_sip_info`: a manual account always uses the RFC 4733 mode, `manual_create` has no DTMF field, so
  `hail-cli` cannot select SIP INFO. The engine supports it (`hail-sip` lab tests).
- `dtmf_inband`: the engine has no in-band DTMF (profile value `inband` maps to its automatic mode).

The report. `interop/.generated/report/` (`INTEROP_REPORT_DIR`): `report.json` (machine readable: counts
and one entry per PBX and scenario with `status` pass, fail or skip, `reason`, `seconds`), `report.md`
(the table, also appended to the GitHub job summary), `records/` (one file per test, with notes such as
the DTMF carrier), `artifacts/` (SIP traces and logs of failed scenarios, SDES keys removed), `test.log`.
A scenario with no record is a failure (`no result was recorded`). The exit code is 1 when any scenario
fails. `HAIL_INTEROP_WAIT_SECONDS` (default 30) is the wait of one step.

CI: `.github/workflows/interop.yml` runs the script on `ubuntu-latest` on pushes to main, pull requests
and by hand, shows the table in the job summary and uploads `report.json`; the lab logs are uploaded when
the job fails.

## End-to-end slice (T2)

One run of the whole chain: the Hail server from `deploy/compose.yaml` in production mode, the lab Asterisk,
`hail-cli` and a SIPp peer.

```
scripts/e2e-tests.sh        # up, run, logs, down; the lab lock is held for the whole run
scripts/e2e-tests.sh up     # secrets, Asterisk, images, Postgres, admin init, server; waits until ready
scripts/e2e-tests.sh run    # build hail-cli for Linux, run crates/hail-cli/tests/e2e, write the report
scripts/e2e-tests.sh logs   # server and PBX logs into the report directory, then a secret scan
scripts/e2e-tests.sh down   # removes what 'up' created, including the generated secrets
```

Needs Podman with a compose provider, `curl`, `openssl`, Python 3 and a Rust toolchain on the host, like the
interop suite, and the same lab lock: it never runs together with `interop-tests.sh` or `sip-lab-tests.sh`.
`run` works once per `up`: the first step signs the administrator in and changes the generated password, and the
seed creates the user, so a second `run` on the same stack fails; run `up` again. `HAIL_IMAGE` names a ready server
image; without it `up` builds `deploy/Containerfile.server` as `localhost/hail-server:e2e`. The server is published on
`127.0.0.1:18080` (`HAIL_E2E_PORT`). `E2E_WAIT_SECONDS` (default 180) is the start-up wait and `HAIL_E2E_WAIT_SECONDS` (default 30) the wait of one test step. The report goes to `interop/.generated/e2e-report` (`E2E_REPORT_DIR`):
`report.json`, `report.md`, `test.log`, the `hail-cli` logs, the SIPp trace in `sipp/` and `lab-logs/`.

Secrets. `deploy/make-secrets.sh` writes the Postgres password, the database URL, the KEK and the administrator
password into a mode 0700 directory of the lab state, and `up` adds the password of the seeded user and the new
administrator password that the test sets at the forced change. In GitHub
Actions every value is registered with `::add-mask::` before anything uses it; nothing prints them, the test reads them
from the files, and the scan fails the run and deletes the file when a generated value appears anywhere in the report
directory (it runs after `run` before the report is printed, and in `logs`; it also fails when the secrets directory
is missing or a secret file is empty, so it cannot switch itself off). The lab passwords (`test-1001`) are not secrets.

How it is wired. `interop/e2e/compose.yaml` adds the lab network to the `server` service, so the server container
resolves `asterisk.lab`. The public URL is `http://127.0.0.1:8080` (production mode accepts `http` for loopback
addresses; `HAIL_DEV_MODE` is not set), and `hail-cli` runs with `--network container:<server>`,
`--allow-loopback-http` and `--sip-ca` (the lab CA reaches `hail-cli` through that flag; the seeded server entry has no `ca_pins`): it shares the network namespace of the server container, so `127.0.0.1:8080` is the server
and the same container reaches Asterisk and the SIPp peer. The test on the host reaches the server through the
published port and sends `Origin: http://127.0.0.1:8080` as the console requires. `hail-cli` uses the memory secret
store, an empty-state data directory mounted from the host, and a tone as audio source.

Steps (each one is a row in the report; a step that did not run is reported as `not run`):

| Step | What has to be true |
|---|---|
| `seed` | the administrator signs in on the hosted console page (forced password change included, session cookie and CSRF token as the API requires) and creates through `/api/v1/admin` only: the SIP server `asterisk.lab:5061` over TLS, a user (password set, change not forced), the SIP account 1001 (password `test-1001`), its assignment to the user, the enabled password method and an organisation policy (`manual_accounts` deny, `srtp_required` false, `offline_grace_days` 7); no SQL |
| `production_mode` | `GET /.well-known/hail`: `dev_mode` false, the issuer is the public URL, method `local` with flow `challenge` |
| `wrong_password` | `signin_answer` with a wrong password stays on the password step (`signIn.step` `challenge`) and the error code is asserted to be `invalid_credentials`, so a rate limit or a server error does not pass; session `none`, no account, and the Asterisk log has no new REGISTER for 1001 three seconds later |
| `sign_in` | the right password through the same step: session `signed_in`, server `devMode` false |
| `account_received` | one provisioned account `sip:1001@asterisk.lab` with the label from the server, the user's e-mail and `manualPolicy` `deny` (the organisation policy reached the client) |
| `registered` | status `registered`; `asterisk -rx 'pjsip show contacts'` lists `1001/sip:...;transport=TLS` and the PBX log holds the REGISTER requests and a 200 for 1001 |
| `call` | `call_dial` to `1006`: the PBX logs the INVITE, the call is `established` in `hail-cli`, hang-up ends it with no failure, and the SIPp peer (`interop/sipp/uas.xml`) saw ACK and BYE and exited 0. Media is not asserted: the peer sends no RTP |
| `old_token` | a second device signs in over raw HTTP (`/oauth/challenge` and `/oauth/token` with PKCE, because `hail-cli` exposes no tokens) and, as a positive control, rotates its refresh token once (200) and uses the new access token (200); after the administrator revokes it, `GET /api/v1/me/profile` with that access token is 401 and the rotated refresh token is refused with 400 `invalid_grant` |
| `revoke` | before the revocation `hail-cli` reports the account `registered` and Asterisk holds the contact; the administrator revokes the `hail-cli` device (`POST /devices/{id}/revoke`); the contact of 1001 is gone from Asterisk within 5 seconds (polled every 100 ms, so the measured time includes the poll; the budget is asserted after the poll too), and the log must show an unregister REGISTER (`Expires: 0`), otherwise the step fails |
| `wiped` | in `hail-cli`, `session.revoked` is true and `accounts` is empty within 5 seconds |
| `restart` | (the memory secret store forgets tokens on every start, so this row does not prove the revocation cleared a cache; `wiped` and the PBX unregister do) `hail-cli` stopped with exit 0 and started again on the same data directory: session `none`, no accounts, sign-in step `address`; no file in the data directory holds the SIP password or the user's password; Asterisk holds no contact |

Out of the slice, on purpose. The browser flow: the server refuses it for the `hail-cli` client and `hail-cli` has no
browser, so only the challenge form is run (`docs/CLI.md`, Known limits). A persistent secret store: `hail-cli` has none
on Linux (`ephemeral` or `memory`), so "the cached password is gone" is asserted on the state and on the data directory,
not on a deleted keychain item. Media between `hail-cli` and the peer.

Observed on 2026-12-12 (Apple silicon, Podman 6.1.4 machine, arm64 containers; two full runs of
`scripts/e2e-tests.sh`, one with the `docker-compose` v5 provider and one with `podman-compose` 1.6.0): 11 of 11 steps
passed in about 24 seconds of test time. The contact left Asterisk 0.3 s and 0.7 s after the revocation was answered, with
one unregister REGISTER in the log, and `hail-cli` had dropped its accounts by the time the revocation request returned
or 0.1 s later. The GitHub job (`.github/workflows/e2e.yml`) has not run yet.

## Edge lab

The Hail edge (`edge/`, a Kamailio that registers with the PBX on behalf of an account and forks its calls to the
device lines) is tested in the lab against Postgres, a separate Asterisk and SIPp phones:

```
scripts/edge-tests.sh        # up, run every check, logs on failure, down; holds the lab lock
scripts/edge-tests.sh down   # removes what an interrupted run left behind
```

The services are behind the compose profile `edge`, so `podman compose up` without `--profile edge` never starts
them: `edge-db` (the pinned `postgres:17`, data in tmpfs), `edge-pbx` (the lab Asterisk image under the name
`edge-pbx.lab` with its own `asterisk/edge-pjsip.conf`: extensions 1001 to 1003, each AOR with `max_contacts=1` and
`remove_existing=no`, so once the edge holds the contact of 1002 a direct registration of 1002 is refused; no published
ports) and `edge` (built from `edge/Containerfile` with the repository root as context, as `localhost/hail-edge:lab`,
read-only, every capability dropped). Nothing is published on the host, so the run does not clash with another lab
run, but it still takes the lab lock.

Status. A complete run has not been confirmed yet. The first CI runs of the job (December 2026) passed every check but
three: `ul.lookup` of a line without a registration, the BYE whose request URI names another connection (the script
picked the wrong probe line as that URI) and the call cap (a dialog of an earlier call was still counted). The checks
for header sanitising, fork exclusion, a second account, the Contact rule table, plain-transport requests from a
non-PBX source, the digest-user mismatch block, the 13-line fork, the dialog count after the inbound calls and the
PBX side's BYE with a missing, foreign, reversed or changed `Route` were added after those runs and have not run anywhere yet; treat a failure as a finding about the lab or the edge, not as
noise.

The lab runs in the CI job `edge` of the workflow `interop`, which uploads the report as the artifact `edge-report`; a green run of that job is the acceptance of the edge slice.

The script applies every server migration to `edge-db` with `psql`, runs `deploy/edge-role.sql`, sets a generated
password for `hail_edge` through stdin, and seeds the rows the way the server will: an organisation, two users (the
second one only a member of a group), the group, a SIP server and the account `1002` in `edge` mode under the domain
`pbx.invalid`, an assignment of the account to the first user and one to the group, five `hail-ios` devices (a to d
of the first user, e of the second), one `edge.edge_line` per device with a random lower-case `line_user` and
password (HA1 from `md5sum`), and later the `edge.edge_upstream` row with the HA1 of `1002:asterisk.lab:test-1002`,
the domain `pbx.invalid` and the host `edge-pbx.lab`. A second account `1003` in `edge` mode is assigned to the first
user, who has a sixth device with line y of that account; its upstream row (`1003:asterisk.lab:test-1003`) is inserted
by the first check of 7 accounts. Thirteen more devices of the second user with lines g01 to g13 of `1002` are written
to `group-lines.sql` and inserted only by the 13-line fork check, which deletes them again. The account domain does not resolve on purpose: REGISTER and
calls reach the PBX only if the edge sends them to the row's host. The edge reaches Postgres as `hail_edge` with a
`pgpass` file and `PGSSLMODE=disable` (lab only; the image default is `verify-full`). Its certificate for `edge.lab`
is signed by the lab CA into `interop/.generated/edge/`; the lab CA is also its `upstream_ca`. The PBX source set of
the edge is two CIDR blocks, the address `edge-db` got on the lab network and the address of `edge-pbx`, written as
`<db>/32, <pbx>/32` so the split at start-up also has to trim a space. The RPC bearer token is generated per run and
mounted as `/run/secrets/rpc_token`; the RPC calls of the script read it inside the edge container, so it never
appears in an argument.

| Check | What has to be true |
|---|---|
| 1 upstream | before the `edge_upstream` row exists a line cannot register and the PBX has no contact for 1002; after the insert and `uac.reg_refresh` it has exactly one, `sip:<account id>@...` (`pjsip show contacts`); a SIPp REGISTER of 1002 straight at the PBX with the right password gets 403, the PBX logs `will exceed max contacts of 1` and still holds only the edge's contact; after `expires` is changed to 120 and the RPC is called again the PBX logs a REGISTER with `Expires: 120` and still holds one contact |
| 1 RPC | with the token, `uac.reg_dump`, `uac.reg_reload` and `ul.dump` get 403, a parameter that is not a UUID (or, for `ul.lookup`, not a line name) gets 400, `uac.reg_refresh` sent as HTTP to SIP TCP 5060 and SIP TLS 5061 gets 403, HTTP over UDP 5060 gets no answer while SIP from the same socket does; without a token, with a random one and with the token as Basic credentials `POST /RPC` gets 401, `GET /metrics` without it 401, an unknown path with it 404; TLS 1.2 with `AES128-SHA` is refused and `ECDHE-RSA-AES128-GCM-SHA256` accepted; one probe address opens 65 TLS connections and only the first 64 complete the handshake, while an `OPTIONS` over TCP from the PBX address gets 200 |
| 1 PBX sources | the edge logs two PBX source networks at start-up; an `OPTIONS` over UDP from the network namespace of `edge-db` (the first block) gets 200 as from the PBX, from a plain lab container 403; from the network namespace of `edge-pbx` over TLS 5061 a REGISTER with line a's digest gets 200 and an INVITE to the account's `l_uuid` without credentials gets 407, the answers a device gets |
| 2 register | a line registers over TLS with its password and gets 200 with `expires=600` (it asked for 3600); `uac.reg_info` answers with `l_uuid`, `flags`, `expires`, `diff_expires`, `timer_expires`, `reg_init` and `reg_delay` and no credential field, `ul.lookup` counts at least one contact for line a and answers exactly `contacts` 0 for an unknown line (usrloc faults with 500 and `AOR not found in location table` or `AOR has no contacts`; the edge maps only those two texts to 0 and keeps every other fault an error); a wrong password, an unknown user, a line deleted from `edge.edge_line`, a line of a `revoked` device and line a's credentials under line b's AOR are refused after the digest; line a's REGISTER gets 200 while the upper-cased line user with line a's own HA1 gets 401, so the user lookup does not fold case; the database refuses a mixed-case `line_user`; a REGISTER and an INVITE whose digest user is `<line>@edge.lab` with a response from an empty or all-zero HA1 get 403 and the edge logs why, and with a second credentials header next to it 400; a REGISTER with a NUL byte in its Contact (in a parameter before `received`, in the URI before `>`, at the start, right before `;received`), an INVITE with a NUL before an `alias` and INVITEs with a bare CR before a second `Contact` or before `P-Asserted-Identity` get 400 and the edge logs it; a REGISTER whose To or From domain is `other.example` gets 403 while the edge domain in upper case gets 200; a REGISTER whose Contact carries `received` (quoted or upper case with spaces), an `alias` in the URI or `received` in the display name gets 200, and among the at most two bindings of the 200 the one whose `received` is the probe's own TLS source has no `alias`; a REGISTER in the Hail client's shape (port 5061 and `transport=tls` in the request URI, To and From, a `Route` header, `Allow`, `;expires=600` on the Contact and no `Expires` header) gets 401 and then 200 whose binding carries `;expires=600`; one REGISTER per branch of the line Contact rule, 0.15 s apart: a Contact without a user part, without a port, with a comma inside a quoted display name, a `sips` URI, a `%41` escape, a 64-character user, a host name, a bracketed IPv6 host and port 0 are bound as the rebuilt `sip:...;transport=tls` Contact (port 0 dropped), while two Contacts in one header (with and without angle brackets), two Contact header lines, an unclosed quote, a `tel` URI, a 65-character user, a `$` or a `%zz` in the user, an underscore in the host, a numeric host that is not IPv4, a 254-character host, `expires=abc` and an 11-digit `expires` get 400; the same Contact with `expires=0` removes the binding, and the edge logs no new `ERROR` line outside the TLS module meanwhile; an `OPTIONS` whose CSeq names INVITE gets 400 and a CANCEL that matches no transaction 481; line b registering from a third TLS connection 1.2 s after the second keeps the second and third contacts only; with the device's user `disabled`, with the account's assignment to the user deleted, and with line e's user taken out of the group the account is assigned to, the line is refused, and registers again once the row is back; with `edge-db` paused (`podman pause`) a REGISTER with a digest gets 503 with `Retry-After: 30` within 10 s (why 10: `edge/README.md`, database timeouts) while the edge's health check and another client's `OPTIONS` pass, and after `podman unpause` the line registers again; the probe prints a UTC timestamp for every message and the steps log keeps the edge's database lines with their container timestamps; every `ha1b` is `md5('ha1b:' \|\| ha1)` |
| 3 inbound | 1001 (SIPp over UDP at the PBX) calls 1002; the registered line rings and answers; once the caller hangs up, once the line sends a re-INVITE, gets 403 for an in-dialog MESSAGE and hangs up, the BYE passing the edge both ways; once the line puts the call on hold with a re-INVITE from the new Contact `sip:hold@...` and the caller's hang-up reaches it as `BYE sip:hold@...`; once the line's 180 and 200 add `Record-Route: <sip:evil.example:9;lr>` and Asterisk's ACK and the caller's hang-up still reach the line through the edge; a line (the probe) answers an INVITE from the PBX address, and the PBX side's BYE names another TLS connection of the probe in its request URI and `alias`: the BYE reaches the answering connection and the other one gets nothing; with no active or early dialog left, a line answers a call from the PBX address (`edge-pbx-bye-*.xml`) four times and the PBX side's BYE comes once without a `Route`, once with only `Route: <sip:proxy.invalid;lr>`, once with the edge's two entries in the order of the 200's `Record-Route` (the reverse of the route set) and once in the right order but with a digit appended to the `did` value of both entries: each time the BYE reaches the line, it and the PBX side get 200, and `/metrics` counts no active and no early dialog within 30 s; a line (the probe) answers an INVITE from the PBX address with a 180 and a 200 whose Contact starts with a NUL byte, a 180 and a 200 with a bare CR before a second Contact with an `alias`, a 200 with a bare CR before `P-Asserted-Identity`, then a 503: the PBX side gets no 180 or 200, only 480, the edge logs the dropped replies and the line gets no ACK for its 200; with lines a and b registered both ring, b answers and a gets CANCEL, then the reverse; after line a registers and closes its TLS connection, with no line process running, the PBX gets 480 from the edge, which logs that the account has no registered line and not that a branch could not be sent (`lookup_filter_mode` 2 skips the contact of a closed connection); with line a and line e each registered by a probe that answers every INVITE with 486, revoking a's device, disabling its user or deleting its assignment (and, the other way round, taking e's user out of the group) before a call from the PBX address (`edge-pbx-busy.xml`) leaves the excluded line without an INVITE while the other line gets exactly one, and the excluded line's own INVITE on its open TLS connection gets 407 while the other line's reaches the PBX (404 for the unknown extension 9100); the edge has no log line for a line left out of the fork, so the checks count INVITEs; 13 group-assigned lines registered at once by one probe all get the PBX's INVITE; once these calls have ended, `/metrics` counts no active and no early dialog within 30 s |
| 4 outbound | the line calls 9198 over TLS with its own digest and holds the call for 45 s; the PBX challenges the edge, sees an `Authorization` header for `1002` and a new INVITE, and answers; the call connects and is hung up; on a second call (extension 9195, added to the PBX's dialplan at run time with `dialplan add extension`) the PBX sends a re-INVITE, the line answers it from the new Contact `sip:refreshed@...`, the PBX's ACK reaches it as `ACK sip:refreshed@...` and the line hangs up; on a third call to 9198 the probe sends in-dialog INFO with the request URI `sip:probe@<PBX address>:9999` and `...;transport=tcp`: both are answered by the PBX itself, and a UDP and TCP listener on port 9999 in the PBX's network namespace receives nothing; an INFO with a NUL in its Contact gets 400; on a call to 9194 (added at run time: `Ringing()`, `Wait(30)`) the line sends CANCEL after the 180, gets 200 for it and 487 for the INVITE, and the PBX logs the CANCEL; after the in-dialog INFO probe a UDP datagram and a TCP connection sent straight to port 9999 are both seen by the listener, so its silence counts; a line's INVITE to 9100 carrying `P-Asserted-Identity`, `P-Preferred-Identity`, `Remote-Party-ID`, `Diversion`, `History-Info`, `Referred-By`, `P-Called-Party-ID`, `Identity`, `P-Charging-Vector`, `Replaces`, `Join`, `Target-Dialog`, a preloaded `Route` and a `Record-Route` (all naming `evil.example`), the From `"Boss evil.example" <sip:<line>@evil.example>` and its own `Proxy-Authorization` reaches the PBX (in its SIP debug log, by Call-ID) with none of those headers, no `evil.example` anywhere, every From `<sip:1002@pbx.invalid>`, only the edge's `Authorization: Digest username="1002", realm="asterisk.lab"` and no `vsf` or `vst` parameter in any request of that Call-ID (the original From stays in the edge's dialog memory); the same INVITE with the From user `boss` and line a's digest gets 407 and the PBX sees nothing of that Call-ID; with a wrong `auth_ha1` in the upstream row and `uac.reg_refresh`, the PBX logs `Failed to authenticate`, `uac.reg_info` shows the next REGISTER more than 150 s away (`reg_retry_interval` 300), and a line's call to 9198 gets 502 and never the PBX's challenge (SIPp fails on any 401 or 407 after its own digest); with the right HA1 back and `uac.reg_refresh`, the next REGISTER is at most 150 s away again and the PBX holds one contact; once these calls have ended, `/metrics` counts no active and no early dialog within 30 s |
| 5 refuse | an INVITE to the account's `l_uuid` from a source outside the PBX set gets 403; an INVITE over UDP from that source towards `edge-pbx.lab` gets 403; an INVITE over TLS without credentials gets 407; a line calling `foreign.example` gets 403 and the edge logs the domain rule; a MESSAGE and a BYE with a To tag and a Route to the PBX that belong to no dialog of the edge get 481; in the last four the PBX sees no new request, and the INVITE counter they compare was at least 1 before; the edge logs both forged requests as matching no dialog; REGISTER, INVITE, OPTIONS and a CANCEL without a transaction over UDP and over TCP 5060 from a plain lab container get 403 and the edge logs all eight as `refusing ... not a PBX source`; during a line's call to 9198 a re-INVITE and a BYE with the dialog's Route set, Call-ID and tags sent over UDP and TCP 5060 from the line's container get 403, the edge logs four `refusing in-dialog ... not a PBX source` lines, `active_dialogs` in `/metrics` does not change, the line's own BYE over TLS then gets 200 and lowers it by one, and the PBX logs a single BYE branch and no re-INVITE of that Call-ID; a stray `200`, `180` and `486` sent over UDP and over TLS with the edge as top Via and the probe as second Via are not relayed, while the probe's own OPTIONS is answered |
| 6 database | as `hail_edge`, `edge.subscriber` is readable while `edge.edge_line`, `edge.edge_upstream`, `device` and `secret` are not, and creating a table in `edge` or `public` is refused; with sequential scans off, `edge.line` and `edge.uacreg` look rows up through `edge_line_account_idx` and `edge_upstream_uuid_idx`; `auth_username` takes `alice@example.com` and 128 characters and refuses a quote, a backslash, a newline and 129 characters; `edge_upstream.transport` takes `udp` and refuses `tls` and `tcp` |
| 7 abuse | with no active or early dialog left at the edge (waited for up to 30 s), nine calls of line a to 9198 over one TLS connection, two new calls a second so that pike (30 requests in 2 s) stays out of it: the first eight connect and are hung up after 8 s, the ninth starts while they are all up, gets 486 and the edge logs the cap once; 120 `OPTIONS` in one burst over one TLS connection are cut by pike (fewer answered, the edge logs the rate limit) while a new source is answered; `GET /metrics` with the token names `registered_users`, the location contacts, `active_dialogs` and `edge_digest_blocks`, and `edge_forks`, `edge_upstream_auth_failures`, `edge_pike_blocked_requests` and `edge_call_cap_refusals` are non-zero |
| 7 accounts | the upstream row of `1003` is inserted and after `uac.reg_refresh` the PBX holds one contact for 1003 (`sip:<second account id>@...`) next to the one for 1002; with line a and line y registered by one answering probe, a call from the PBX address to each account rings only that account's line (one INVITE each, To naming its account); line y's call to 9100 reaches the PBX with From `<sip:1003@pbx.invalid>`, the digest of 1003 only and no `vsf` or `vst` parameter; with no dialog left, line a connects eight calls to 9198 and gets 486 for the ninth while line y's call to 9100 meanwhile gets 404, not 486, and the edge logs the cap once for 1002 and never for 1003 |
| 8 stop | with `credential_mode` switched to `static` and the upstream row still active, `edge.uacreg` shows flags 1, `uac.reg_refresh` and `uac.reg_unregister` make the PBX drop the contact and no REGISTER follows for 12 s, and switching back registers again; with line a registered, `state = 'disabled'` makes line b's REGISTER fail and an INVITE from the PBX address get 480 without a fork; `uac.reg_refresh` and `uac.reg_unregister` make the PBX log a REGISTER with `Expires: 0` and drop the contact; after `uac.reg_remove` an INVITE from the PBX address gets 404 and line a gets nothing |
| 9 abuse | with the upstream row inserted again and line b registering, one probe source sends 25 REGISTERs of the revoked line d and 25 of an unknown line, each with its own digest: all get 401 and an `OPTIONS` from that source still gets 200; then 25 REGISTERs of line b with a wrong password, 0.15 s apart: the first 20 get 401, the other 5 and the next `OPTIONS` get no answer, the edge logs exactly one block at 20, and an `OPTIONS` from a new source gets 200; then a new source sends 25 REGISTERs under line b's AOR with line a's valid digest (`auth_check` flag 1 answers -8): its first `OPTIONS` gets 200, the first 20 REGISTERs get 401, the rest and the next `OPTIONS` no answer, the edge logs one more block, and another source gets 200; these are the last checks because the blocked addresses stay blocked for 10 minutes |

A phone line is a SIPp process that registers (`edge-register.xml`), stays up and answers the edge's INVITE as an
out-of-call scenario (`-oocsf edge-line-answer.xml`, `edge-line-answer-rr.xml`, `edge-line-hangup.xml`,
`edge-line-hold.xml` or `edge-line-cancelled.xml`). The INVITEs of check 8, of the NUL, bare CR, `alias` and PBX BYE checks in 3
and of the fork, 13-line and account checks (`edge-pbx-direct.xml`, `edge-pbx-alias-bye.xml`, `edge-pbx-bye-*.xml` and
`edge-pbx-busy.xml`, which add the run suffix to the branch and the From tag) come from a SIPp that shares
the network namespace of `edge-pbx`, so they have the PBX's source address. Without the suffix two such runs within
32 seconds send the same branch from the same address and port, and the edge's `tm` takes the second INVITE for a
retransmission of the first and answers it with the first call's last reply. SIPp matches a response to its call by the Call-ID it generated, so the Call-ID must stay as `[call_id]`. The callers
at the PBX use the `edge-pbx-call*.xml` scenarios, which add a per-run suffix (`-key run`) to every Via branch: each
SIPp container runs as the same process id, so plain `[branch]` values repeat from run to run, and Asterisk matches a
BYE to a 32-second-old transaction of an earlier caller by its branch alone. The checks that SIPp cannot express (digest
user with a domain, NUL bytes and bare CRs, Contact rebuilding and shapes, To and From domains, the client's REGISTER
shape, the paused database, the per-address connection cap, the PBX address over TLS, in-dialog INFO towards another
port, forged in-dialog requests, stray replies, HTTP over UDP, the contact limit, pike, the digest blocks, header
sanitising, lines that answer busy and count their INVITEs, calls of two accounts at once, requests over plain UDP and
TCP from a non-PBX source and the case check) are a short Python probe that runs in the edge image (the port listener, the TCP `OPTIONS` of the connection cap check and the TLS
check from the PBX address run it in the network namespace of `edge-pbx`, the first PBX source block check in that of
`edge-db`); it reads the line passwords from the same mounted CSV directory as SIPp. Each check prints `PASS` or
`FAIL`; the first failure stops the run, prints the tail of the SIPp log, the notes of that check only and the reason
(the script line the check stopped after and its last commands with their values, from a shell trace of the check kept
in the lab state directory; a trace line holding a generated secret is left out), writes the same notes and reason to
`steps.log` and saves the container logs, with container timestamps, to `interop/.generated/edge-report`
(`EDGE_REPORT_DIR`). With `EDGE_KEEP_GOING=1` (set in CI) a failed check
is printed and the run goes on, lists the failed checks at the end and exits 1; checks that rely on the state of an
earlier one can fail with it. `EDGE_WAIT_SECONDS` (default 420) is the start-up
wait and `EDGE_STEP_SECONDS` (default 30) the limit of one step. The run removes its containers together with their
anonymous volumes.

Secrets. The Postgres and `hail_edge` passwords, the RPC token and the line passwords are generated for every run into
a mode 0700 directory of the lab state and removed with the lab; they are passed to the containers as mounted files,
never as arguments or environment values, and in GitHub Actions they are masked first. SIPp gets only the subdirectory
with its CSV files. A scan of the report directory fails the run and deletes any file that holds one of them. The PBX
passwords (`test-1002`) are lab values, not secrets.

The Kamailio image is `linux/amd64` only; on Apple silicon it runs under emulation and needs the longer start-up wait.

## Known limitations of the Hail SIP engine

Found with the lab and the scripted peers. The vendored baresip and libre are not patched, so the
first, fourth, fifth and sixth items stay until upstream changes or the engine stops relying on that
code.

- A REFER inside the early dialog of an incoming call that is still ringing is answered 202 by
  baresip, which moves the call to its transfer state before the engine sees the request. The engine
  declines the transfer (NOTIFY 403), but the call can no longer be answered: `answer` fails at once
  with EINVAL. `reject` and `hangup` still work. Only the caller's own call is affected.
- An incoming REFER whose Refer-To carries `?Replaces` is declined with 400. Hail cannot yet be the
  transferee of someone else's attended transfer. The app is not told about REFERs refused this way, or
  for any other reason before a request is created; it sees `TransferRequested` for admitted requests
  and `TransferRequestWithdrawn` when one is replaced, expires or loses its call. When the call ends,
  its requests are withdrawn before its `Terminated`, so `Terminated` stays the last event of a call.
- `accept_transfer` does not restrict the target address. A REFER may name a loopback, RFC 1918 or
  link-local (169.254.0.0/16) host, so an app that accepts transfers automatically lets the remote
  party make Hail call such addresses.
- For an attended transfer baresip copies the remote tag of the consultation call into the Refer-To
  without escaping it, and the tag cannot be read through baresip's public API. The engine checks the
  peer URI and the Call-ID of that call before sending (`InvalidTarget`), not the tag. The tag is
  chosen by the consultation party: the To tag of its answer when Hail placed the consultation call,
  the From tag when Hail received it. The Refer-To goes to the party being transferred, so a crafted
  tag can add URI headers (`Route`, `Call-Info`, a second `Replaces`) to the INVITE that this party's
  user agent then sends to the consultation party itself, or end the URI early with `>`. It cannot add
  CR or LF, because libre ends the tag at whitespace. Hail itself is not affected. This is accepted as a
  known limitation; attended transfer stays available.
- A hold or resume re-INVITE that does not get an SDP answer is given up after
  `hold_outcome_timeout` (32 seconds by default, 1 to 300). This covers a peer that sends only a
  provisional response (libre runs no timer after one), a 2xx without SDP, and a transport error other
  than a timeout; in all three libre keeps the offer open and will not send another one on that call.
  Until the deadline, hold and resume return `Busy` and queued DTMF waits. At the deadline the engine
  reports the hold state the call really has, hold and resume return `InvalidState` instead of `Busy`,
  and queued DTMF is sent unless the call is held. If a final refusal comes later, the engine rolls the
  hold state back as it does for a 488, and hold and resume work again. A re-INVITE without any
  response ends the call after 32 seconds. A 491 is in practice always treated as a refusal: the engine
  checks the call at least once a second, which is before libre's own retry (1 second on the side that
  received the call, 3 seconds on the side that placed it), so it rolls the hold state back and the app
  may try again.
- An outgoing transfer whose result does not arrive within `transfer_outcome_timeout` (90 seconds by
  default, 1 to 300) is reported as `Failed` without a status. baresip does not pass on the
  provisional NOTIFYs, so a target that keeps ringing looks the same as a party that never reports. A
  result that comes after the deadline is still used: a success is reported as `Succeeded` and the call
  ends as `Transferred`; a failure is not reported a second time. Until such a result comes or the call
  ends, a new transfer of the same call returns `Busy`, because the first one may still complete. When
  the transferred party never answers the REFER, or its subscription ends with an error, baresip does
  not tell the engine, so that call cannot be transferred again; it can still be held, resumed or hung
  up.

## Adding a PBX

1. Add `<name>/` with the server configuration; listen on a unique TLS port, a unique UDP/TCP port and
   a non-overlapping RTP range, and read the certificate from `/certs`.
2. Add the name to the `hosts` array in `certs/gen.sh`.
3. Add a service to `compose.yaml` with `container_name: hail-interop-<name>`, the `<name>.lab`
   hostname and network alias, a healthcheck, and the published ports on `127.0.0.1`.
4. Add the name to `pbxs` and the TLS port to `tls_port` in `run.sh`.
5. Add test users 1001-1003 with the passwords above, and an account line to `baresip/accounts`.

## Images

Pinned by tag and digest in `compose.yaml`: `docker.io/andrius/asterisk`, `ghcr.io/kamailio/kamailio`
and `docker.io/safarov/freeswitch`. The FreeSWITCH image is a community build, not an official
FreeSWITCH image, and it is `linux/amd64` only. To replace it, build your own image from the
FreeSWITCH source or packages, keep `/etc/freeswitch` as
the configuration directory, provide `fs_cli` for the healthcheck, and change the `image:` line (drop
`platform: linux/amd64` for a native build). Base image of the SIPp and baresip builds:
`debian:trixie-slim`, pinned by digest. These are test containers: they are not linked into Hail and
not shipped (several are GPL).

## Notes for running the lab

- Media from the host does not work yet. The published RTP ports are reachable, but the SDP carries
  container addresses. Asterisk needs `external_media_address` and `external_signaling_address` (plus
  `local_net`) on the transport and FreeSWITCH needs `ext-rtp-ip` and `ext-sip-ip` in the profile, set to
  an address the host can reach; neither is configured. The interop suite does not need it: `hail-cli` and
  baresip run inside the compose network.
- `kamailio.lab` does not resolve from the host and Kamailio advertises it in `Record-Route`; a client
  on the host would need a hosts entry. `asterisk.lab` and `freeswitch.lab` are not advertised that way.
- FreeSWITCH start time: about 20 seconds to about 4 minutes under qemu emulation on Apple silicon;
  not measured natively.
- Compose provider in CI: `podman compose` needs `docker-compose` or `podman-compose` installed. The
  interop workflow installs `podman-compose` 1.6.0 like the deploy smoke job; `run.sh up` has been run
  with `docker-compose` v5 only. Published ports are bound to `127.0.0.1`. `compose.yaml` sets `x-podman: in_pod:
  false`: `podman-compose` otherwise puts the services into one pod, and podman refuses a helper container started
  with `--network container:<service container>` (the edge lab probes use it to send from the PBX address) when the
  service container is in a pod and the helper is not. `docker-compose` ignores the key.

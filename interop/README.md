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
  only). Not verified: that Asterisk offers SDES optimistically on calls it originates; any SDES offer
  made by FreeSWITCH.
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

One-off calls from another user: mount your own `config` and `accounts` over `/etc/baresip` and run
`baresip -e "/dial sip:1003@asterisk.lab" -t 15` in the lab network (`hail-interop_lab`).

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

## Notes for the future interop suite

- Media from the host does not work yet. The published RTP ports are reachable, but the SDP carries
  container addresses. Asterisk needs `external_media_address` and `external_signaling_address` (plus
  `local_net`) on the transport and FreeSWITCH needs `ext-rtp-ip` and `ext-sip-ip` in the profile, set to
  an address the host can reach; neither is configured.
- `kamailio.lab` does not resolve from the host and Kamailio advertises it in `Record-Route`; a client
  on the host would need a hosts entry. `asterisk.lab` and `freeswitch.lab` are not advertised that way.
- Recommended: run the client under test inside the compose network (`hail-interop_lab`), like SIPp and
  baresip, so names, ports and media addresses are the real ones.
- FreeSWITCH start time: about 20 seconds to about 4 minutes under qemu emulation on Apple silicon;
  not measured natively.
- Compose provider in CI: `podman compose` needs `docker-compose` or `podman-compose` installed. With
  rootless Podman the `docker-compose` binary talks to the Podman socket through `podman compose`; not
  verified in a CI environment. Published ports are bound to `127.0.0.1`.

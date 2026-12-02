# Hail interop lab

Three SIP servers in Podman containers for testing the Hail client against standard PBXs, plus
SIPp and a baresip far end. Everything is for testing only: passwords are obvious, certificates are
generated locally and never committed.

## Requirements

- Podman with a compose provider (`podman compose`; the lab is tested with `docker-compose` v5 as the
  provider, `podman-compose` also works). Docker itself is not used.
- `openssl` and `bash` on the host.
- On Apple silicon the FreeSWITCH and Kamailio images are `linux/amd64` only and run under emulation.
  FreeSWITCH can need up to a few minutes to become ready there; `up` waits up to
  `INTEROP_WAIT_SECONDS` (default 420). On x86-64 Linux everything runs natively.

## Usage

```
interop/run.sh up              # certificates, Asterisk, FreeSWITCH, Kamailio; waits until healthy
interop/run.sh status
interop/run.sh register-test   # SIPp registers 1001 over TLS on each PBX; non-zero exit on any failure
interop/run.sh logs asterisk   # also freeswitch, kamailio, baresip; extra args go to compose logs (-f, --tail 50)
interop/run.sh down            # stops all services, including optional profiles, and removes volumes
```

`register-test` prints a table. `TLS-CERT` checks that the server certificate chains to the lab CA and
matches the host name (`<pbx>.lab`); `REGISTER` is the SIPp digest registration over TLS.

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

## Certificates

`certs/gen.sh` writes to `interop/.generated/` (git-ignored) and is a no-op while the files are valid for
more than seven days; `certs/gen.sh --force` regenerates. Give clients `interop/.generated/ca.pem`.
Per-PBX files are in `interop/.generated/<pbx>/`. The `sipp` directory holds the SIPp client certificate.

## TLS, SRTP and NAT settings

- TLS 1.2 or newer, no client certificate required.
- SDES-SRTP is allowed, never required. Asterisk offers it optimistically and accepts both `RTP/AVP` and
  `RTP/SAVP` offers. FreeSWITCH answers `RTP/SAVP` offers with SDES and plain `RTP/AVP` offers without
  encryption; it rejects `a=crypto` inside an `RTP/AVP` media line, so clients must use `RTP/SAVP` for SRTP
  there (baresip `mediaenc=srtp-mand`; `mediaenc=srtp` works on Asterisk only).
- Symmetric RTP and NAT-friendly settings: Asterisk `rtp_symmetric`, `force_rport`, `rewrite_contact`,
  `direct_media=no`; FreeSWITCH `NDLB-force-rport` and `aggressive-nat-detection`; Kamailio `force_rport`
  and contact aliases (`add_contact_alias`, `handle_ruri_alias`), so calls reach clients over their
  registration connection.
- DTMF: RFC 4733 on every PBX. Codecs: PCMU, PCMA, G.722 on Asterisk and FreeSWITCH; Opus is configured on FreeSWITCH.

## SIPp

The `sipp` image is built from the SIPp 3.8.0 release (`sipp/Containerfile`). The Debian package
(3.7.3) fails TLS handshakes against these servers, so it is not used.

Scenarios in `sipp/`:

- `register.xml`: REGISTER, 401, REGISTER with digest, 200. Users from `users.csv` (first line is used with `-m 1`).
- `call.xml`: INVITE with digest (401 or 407), 200, ACK, three seconds, BYE.

Run a scenario by hand (the lab must be up):

```
podman compose -f interop/compose.yaml --profile tools run --rm sipp asterisk.lab:5061 \
  -sf /scenarios/call.xml -inf /scenarios/users.csv -key domain asterisk.lab -s 9196 -m 1 \
  -t l1 -tls_ca /certs/ca.pem -tls_cert /certs/client/cert.pem -tls_key /certs/client/key.pem
```

The domain is passed with `-key domain` and the dialled number with `-s`.

## baresip far end

`baresip/Containerfile` builds baresip and libre v4.13.0 from source. `baresip/accounts` registers user
1003 on all three PBXs over TLS with server verification (`/certs/ca.pem`), auto-answer on, audio from
`ausine` (440 Hz) and written to `/tmp/baresip-rx.wav`. The control TCP port is 4444 inside the network
(`ctrl_tcp`); `menu` and `debug_cmd` are loaded.

```
podman compose -f interop/compose.yaml --profile baresip up -d baresip
interop/run.sh logs baresip
```

One-off calls from another user: mount your own `config` and `accounts` over `/etc/baresip` and run
`baresip -e "/dial sip:1003@asterisk.lab" -t 15` in the lab network (`hail-interop_lab`).

## Adding a PBX

1. Add `<name>/` with the server configuration; listen on a unique TLS port, a unique UDP/TCP port and
   a non-overlapping RTP range, and read the certificate from `/certs`.
2. Add the name to the `hosts` array in `certs/gen.sh`.
3. Add a service to `compose.yaml` with `container_name: hail-interop-<name>`, the `<name>.lab`
   hostname and network alias, a healthcheck, and the published ports on `127.0.0.1`.
4. Add the name to `pbxs` and the TLS port to `tls_port` in `run.sh`.
5. Add test users 1001-1003 with the passwords above, and an account line to `baresip/accounts`.

## Images

Pinned by tag and digest in `compose.yaml`: `docker.io/andrius/asterisk`, `docker.io/safarov/freeswitch`,
`ghcr.io/kamailio/kamailio`. Base image of the SIPp and baresip builds: `debian:trixie-slim`, pinned by
digest. These are test containers: they are not linked into Hail and not shipped (several are GPL).

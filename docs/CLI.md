# hail-cli

`hail-cli` is the scriptable client over the same core as the desktop app (`hail-client`). It has no daemon
and no socket: `run` is one process that reads requests from stdin and writes state and results to stdout.
The request names and arguments are the ones of [BRIDGE.md](design/BRIDGE.md) section 5; the wire format is
section 3 and 4. Design: BRIDGE.md section 9.

## Commands

```
hail-cli run [--data-dir DIR] [--secret-store auto|login-keychain|memory]
             [--audio platform|files:DIR] [--sip-ca FILE]... [--allow-loopback-http]
hail-cli discover [--allow-loopback-http] ADDRESS
hail-cli version
```

- `run`: the session. `--data-dir` defaults to `~/Library/Application Support/hail-cli` on macOS and to
  `$XDG_DATA_HOME/hail-cli` or `~/.local/share/hail-cli` elsewhere. Two instances on one host need two
  data directories. `--secret-store` (or the environment variable `HAIL_SECRET_STORE`; the flag wins) picks
  the secret store; the default is `auto`. On Linux CI and on unsigned macOS builds `auto` gives
  `ephemeral`, so every `run` signs in again through stdin. There is no file store.
  `--audio` (or `HAIL_AUDIO`) picks `platform` (default) or `files:DIR`. Linux has no platform audio, so use
  `files:DIR`. DIR must be absolute and hold `source.wav`, which can be empty; received audio goes to
  `DIR/sink.wav`. Two instances need two audio directories. The paths `DIR/source.wav` and `DIR/sink.wav` must be
  UTF-8, at most 120 bytes and free of whitespace, control characters, commas and semicolons; otherwise exit 2.
  DIR must be private to the user: in a shared directory such as `/tmp` another user can pre-place `sink.wav` as a
  symlink. Use a directory with mode 700 (for example one made by `mkdir -m 700`).
  `--sip-ca FILE` (repeatable, or `HAIL_SIP_CA`) trusts these CA files for SIP TLS instead of the system roots,
  for the lab PBX. `HAIL_SIP_CA` holds exactly one path; repeat the flag for several files. The CLI checks only
  that the file exists and that its path is UTF-8 (exit 2); an unreadable or invalid CA file is found when the
  engine starts and is exit 1. A flag wins over its variable, and an empty `HAIL_AUDIO` or `HAIL_SIP_CA` counts as
  unset. These settings come only from the command line and the environment; no stdin request can change them.
  `--allow-loopback-http` works as under `discover` and logs a warning at start.
- `discover [--allow-loopback-http] ADDRESS`: prints the server and its sign-in methods as one JSON line. The
  address is a URL, a host or an e-mail address. Only HTTPS is used unless `--allow-loopback-http` is given; then
  plain HTTP is accepted for loopback hosts. Use it only against a server you started yourself: another local user
  who binds that port sees the password. A method that this client cannot use (an unknown flow) is listed with
  `"kind": "unsupported"` and the exit code stays 0; the check of `min_client_version` is not done yet, so exit
  code 3 never means "needs a newer version". `discover` prints `"kind": "browser"` for a browser-flow method,
  which `run` cannot start (`run` uses a no-browser opener, so password methods go through the in-process
  challenge form).
- `version`: prints `hail-cli <version>`.

Passwords never go on the command line. They travel in `signin_answer` and `manual_create` requests on stdin.

## `run` protocol

One JSON object per line, at most 64 KiB.

stdin, a request (`args` may be left out for requests without arguments):

```json
{ "id": "7", "cmd": "call_dial", "args": { "accountId": "line-1", "target": "100" } }
{ "id": "8", "cmd": "signin_answer", "args": { "stepId": "s1", "values": { "password": "..." } } }
{ "cmd": "shutdown" }
```

stdout, in order of arrival:

```json
{ "type": "snapshot", "rev": 1, "state": { "secretStore": { "backend": "memory", "reason": null }, "...": "..." } }
{ "type": "slice", "rev": 2, "slice": "calls", "value": [] }
{ "type": "result", "id": "7", "ok": true, "value": {} }
{ "type": "result", "id": "7", "ok": false, "error": "refused" }
```

- The first line is a full `snapshot`. `secretStore.backend` names the store in use; `ephemeral` comes with a
  `reason`. Later lines are `slice` messages of the state that changed.
- A result is written after the state messages that reflect its effect.
- `id` is a string or a number and is copied into the result. A request without a readable id is answered with
  `"id": null`. Ids are echoed, not checked for uniqueness: two requests with the same id are both answered with
  that id.
- `error` is one of the codes of BRIDGE.md section 2 (`refused`, `busy`, `not_found`, `invalid_argument`, ...).
  A line that is not a JSON object, is longer than 64 KiB, has an unknown `cmd` or fields other than `id`,
  `cmd` and `args`, or has invalid arguments is answered with `invalid_argument`, and the process goes on. The
  error never repeats the input.
- Requests run at the same time. A second sign-in step while one runs is `busy`; answers can come in a different
  order than the requests, so match them by `id`. At most 32 requests run at once; further lines wait in the pipe.
- End of input and `{ "cmd": "shutdown" }` stop reading, wait for the running requests (up to 30 seconds), answer
  `shutdown` with `"ok": true` and stop the client. A closed stdout (broken pipe or connection reset) stops the
  process at once with exit 0: it does not wait for running requests and does not answer `shutdown`. Any other
  write error on stdout is a runtime failure (exit 1).
- Logs go to stderr through the redacting writer. Input lines are never logged, and the logs never carry request
  arguments.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | clean stop (end of input, `shutdown`, closed stdout), or `discover` and `version` succeeded |
| 1 | runtime failure: the client did not start (this includes an unreadable or invalid CA file), the core or the SIP engine stopped, stdin failed, stdout could not be written (other than a closed pipe), the state stream ended, requests were still running at the shutdown deadline |
| 2 | usage error: wrong command line, unknown `HAIL_SECRET_STORE`, a bad `--audio`/`HAIL_AUDIO`, a missing `source.wav`, a missing CA file or a CA path that is not UTF-8, an address that is not valid |
| 3 | discovery failed: no server at the address, an answer that is not valid, too many or refused redirects |
| 4 | network or TLS failure |

A failed request is a JSON result, never an exit code.

## Known limits

- The request line is read into a buffer that is wiped when it is dropped. What the process does not wipe is the
  intermediate parsed JSON value and the remnants of the buffer left behind when it grew (BRIDGE.md section 7,
  known gap). Secret values are wiped once they leave the request.
- The browser sign-in is not available: the server refuses it for the `hail-cli` client, so `hail-cli` reports
  the browser as unavailable and a password (`challenge`) method is answered as a form through `signin_answer`.

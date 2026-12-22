# Deploying the Hail server

This guide installs the Hail server and PostgreSQL 17 on one host with Podman, either with a compose file or with Quadlet units for systemd. Design background is in [SERVER.md](SERVER.md) section 10; this page is the runbook. Every command below was run against the files in `deploy/` with a locally built image. Five things were not run: pulling a published image (sections 3 and 8), traffic through a real reverse proxy and the peer-address probe on a Linux host (section 6), the restart service after a reboot (section 4), and the Quadlet variants of backup and key rotation (section 9).

All values in the examples that you must replace look like `hail.example.com`, `admin@example.com` or `CHANGE_ME_...`. Nothing in the repository is a real secret.

## 1. What is in `deploy/`

| File | Purpose |
|---|---|
| `Containerfile.server` | Builds the server image: Node stage that builds the admin console, Rust build stage that embeds it, distroless `cc-debian12:nonroot` run stage, user `nonroot` (65532), no shell. |
| `compose.yaml` | Server and PostgreSQL 17, one-shot `admin-init` and `cli` services (profile `tools`). |
| `compose.rotation.yaml` | Override that mounts the previous key encryption key during a rotation (section 8). |
| `env.example` | Settings for compose; copy to `deploy/.env`. |
| `make-secrets.sh` | Creates the secret files with mode 0400, never overwrites an existing one. |
| `quadlet/` | Quadlet units for systemd hosts. |
| `smoke.sh`, `check-runtime.sh`, `run-smoke.sh` | The CI smoke test, which you can also run by hand (section 11). |

What the files enforce, and CI checks with `scripts/check-deploy.py` and `deploy/check-runtime.sh`:

- both containers run with a read-only root filesystem, all capabilities dropped (PostgreSQL gets back only the five its start-up script needs) and `no-new-privileges`;
- the server runs as the unprivileged user 65532; PostgreSQL drops to `postgres` after its entrypoint prepared the data directory;
- PostgreSQL publishes no port and sits on an internal network without a route out; the server is the only container on the edge network;
- the server publishes only its API port, bound to `127.0.0.1` unless you change `HAIL_BIND`; the metrics port 9090 is never published;
- secrets reach the containers only as files (`HAIL_DATABASE_URL_FILE`, `HAIL_SECRETS_KEK_FILE`, `POSTGRES_PASSWORD_FILE`) with mode 0400; no secret is in an environment variable, in the compose file, in the image or in the shell history;
- the PostgreSQL image and every base image of `Containerfile.server` are pinned by digest; the console is installed from `pnpm-lock.yaml` with `--frozen-lockfile` and the server is built with the `console-embed` feature.

One limit to know: the server connects to PostgreSQL as the `hail` user, which `POSTGRES_USER` makes the PostgreSQL superuser of this instance. The database holds only Hail's data and is reachable only from the server's network, but a separate role with just the rights of the schema would be a second line of defence; the files here do not create one.

## 2. Requirements

- A Linux host with Podman and, for compose, a compose provider: `podman-compose` 1.6.0 and `docker-compose` 5.5 (through the Podman socket) were both used with Podman 6.1.4 on arm64, rootless. The compose file works only with rootless Podman, run by an ordinary user who owns the secret files; on a host where Podman runs as root, use Quadlet (section 9). Quadlet needs Podman 5 or newer (`Notify=healthy`) and systemd. CI uses the Ubuntu runner's Podman, `podman-compose` 1.6.0 and x86_64.
- A DNS name and a TLS-terminating reverse proxy in front of the server (section 6). The server speaks plain HTTP on its API port.
- `openssl`, and `jq` and `curl` for the smoke test.
- At least 512 MiB of memory for the server container: processing an uploaded picture peaks at about 190 MiB for the largest allowed image, and the server processes one picture at a time.

## 3. The image

Use the published image `docker.io/globalartltd/hail-server`, pinned to a release tag or a digest, never `latest`:

```
HAIL_IMAGE=docker.io/globalartltd/hail-server:CHANGE_ME_TO_A_RELEASE_TAG_OR_DIGEST
```

Or build it from a checkout. Use `--format docker`: the default OCI format drops the `HEALTHCHECK` instruction.

```
podman build --format docker --file deploy/Containerfile.server --tag localhost/hail-server:local .
```

The image carries the admin console. Its first stage (`node:24-bookworm-slim`, pinned by digest) installs `pnpm` 12.21.0, installs the console's packages from `pnpm-lock.yaml` with `--frozen-lockfile` and runs `pnpm --filter @hail/console build`; the Rust stage copies `console/dist` next to the sources and builds with `cargo build --release --locked -p hail-server --features console-embed`, which embeds every file of `console/dist` in the binary. The server then answers on `/console/` with the console. Node and the build tools stay in the build stage; the run stage gets only the binary.

Without the `console-embed` feature (`cargo build`, `cargo test` and CI's Rust jobs) nothing is embedded, no Node is needed, and every path below `/console/` other than the sign-in routes answers 404. With the feature, `console/dist` must exist when Cargo compiles the server: build the console first (`pnpm install --frozen-lockfile && pnpm --filter @hail/console build`), or the compilation stops with `console/dist is not a directory`. Cargo watches `console/dist` when the feature is on, so a later console build is picked up by the next `cargo build`. Source maps (`*.map`) are never embedded.

How the console is served:

- `GET /console` and `GET /console/` answer with `index.html`, `Cache-Control: no-cache` and an `ETag`; a matching `If-None-Match` gets 304. Files under `/console/assets/` carry a content hash in their names and are served with `Cache-Control: public, max-age=31536000, immutable`; other files are revalidated like the index.
- A path below `/console/` whose last segment has no `.` answers with `index.html`, so the console's own links can be opened and reloaded; one trailing `/` is allowed (`/console/users/`). A path whose last segment has a `.` is a file and answers 404 when the bundle has no such file. A path with a `%`, a `\`, a space, a non-ASCII character, an empty segment or a segment that starts with `.` answers 404. `/console/sign-in`, `/console/callback`, `/console/sign-out`, `/console/session`, everything below `/console/api/` and everything below `/console/assets/` never fall back to the console.
- Paths with `%`, `\`, control characters, an empty segment or a segment that starts with `.` answer 404; the server never decodes or normalises them. Files are looked up in the embedded bundle only, never on disk.
- Every answer below `/console/` other than the sign-in routes carries `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and a `Permissions-Policy` that grants no powerful feature (camera, microphone, geolocation and others). The policy allows no inline script or style: the console must not use inline `<script>`, `<style>`, `style` attributes in markup or `data:` URLs.

## 4. Install with compose

Run every command in this section as an ordinary user with rootless Podman, not as root and not with `sudo`. The compose file maps that user to the server's user 65532 (`userns_mode: keep-id`), which is what lets the server read the 0400 secret files; files owned by root stay unreadable for it and the server fails to start. On a rootful host use Quadlet (section 9).

```
cd deploy
cp env.example .env
```

Edit `.env`: set `HAIL_IMAGE`, `HAIL_PUBLIC_URL` (the public `https` URL clients will use; the server refuses an `http` URL except for localhost), `HAIL_ADMIN_EMAIL` and, if a proxy is in front, `HAIL_TRUSTED_PROXIES` (section 6). Leave `HAIL_GRAVATAR=false` unless you have decided to share e-mail hashes with Gravatar (section 13). `.env` is ignored by git.

Create the secrets. The directory is created with mode 0700 and every file with 0400; running the script again only fills in files that are missing.

```
./make-secrets.sh ./secrets
```

This writes `postgres_password`, `database_url` (which holds the same password), `kek` (the key encryption key, 32 random bytes in base64) and `admin_password`. Back up `kek` now and keep it apart from database dumps (section 7).

Start PostgreSQL, create the first administrator, start the server:

```
podman compose up --detach postgres
podman compose --profile tools run --rm -T admin-init
podman compose up --detach server
podman compose ps
curl -fsS http://127.0.0.1:8080/.well-known/hail
```

`admin-init` runs `hail-server admin init --email "$HAIL_ADMIN_EMAIL" --password-file /run/secrets/admin_password`; the `tools` profile keeps it and the `cli` service out of a plain `up`. It prepares the database, then refuses to run once any account exists: run twice, the second run exits with status 1 and creates nothing. The password in `admin_password` is one-time: the first sign-in at the console makes the administrator choose a new one. After that, delete the file (`rm -f secrets/admin_password`; the file is read-only but you own the directory).

The `curl` talks to the published port on the host. Through the proxy (section 6) the same document is at `https://hail.example.com/.well-known/hail`.

Do not run `admin init` without `--password-file` in a container: the generated password is printed to the container log, and whatever collects the log keeps it until someone has changed it.

After a reboot of the host nothing restarts the stack by itself: `restart: unless-stopped` only applies while Podman is running. Enable the restart service for your user once, with lingering so that it starts without a login:

```
loginctl enable-linger "$USER"
systemctl --user enable --now podman-restart.service
```

Stop with `podman compose stop server postgres`. The server gets 45 seconds (`stop_grace_period`): it reports not ready for `server.drain_secs` (5), then waits up to `server.shutdown_timeout_secs` (30) for requests in flight. A shorter timeout ends it with status 137 and cuts those requests off.

## 5. Development mode

`HAIL_DEV_MODE=1` creates a well-known `admin` account for trying Hail out on a laptop. It is for probes only: do not put it in `.env`, a unit or a compose override on a host that real users reach. The server records dev mode in discovery, console, logs, metrics and audit, binds it to loopback unless a second flag is set, and refuses to start in production mode while the development account exists (`admin reset-password` fixes that). Nothing in `deploy/` sets it.

## 6. Behind a reverse proxy

The proxy terminates TLS and forwards to `127.0.0.1:8080` (or the address in `HAIL_BIND` and `HAIL_PORT`). It must pass WebSockets and must not add an `Authorization` header: the admin API refuses every request that carries one, so Basic auth in front of the server cannot work.

Forward `/console/` unchanged, without rewriting the path and without a cache of its own that ignores `Cache-Control`: the console index must be revalidated, or browsers keep loading a script that a newer release removed.

Tell the server which proxies to trust, as a comma-separated CIDR list, in `.env`:

```
HAIL_TRUSTED_PROXIES=10.0.0.0/8
```

`10.0.0.0/8` is only a placeholder: list the address the server sees the proxy from. For a proxy on another host that is its own address. For a proxy on the same host, which connects to the published port on `127.0.0.1`, the address inside the container is not `127.0.0.1` and depends on how Podman forwards the port, so read it instead of guessing. This throw-away container prints the peer of a connection made the same way (the `Foreign Address` column); start it, and from a second terminal on the host run `curl` against the port and then `netstat`:

```
podman run --rm --name hail-peer-probe --publish 127.0.0.1:18081:8080 docker.io/library/alpine:3 sh -c 'nc -l -p 8080 >/dev/null & sleep 60'
curl --max-time 20 http://127.0.0.1:18081/ & sleep 2; podman exec hail-peer-probe netstat -tn
```

Warning. Without `trusted_proxies` the server sees every client at the proxy's address. All failed sign-ins and all token requests then share one rate-limit bucket, a flood from one client locks everyone out, the network of the proxy becomes a "known network" for every account that signs in through it, and the per-name sign-in lock is in effect switched off. Set it, and list only your own proxies: the server believes the `X-Forwarded-For` the listed proxies send, so a wrong entry lets clients choose their own address.

## 7. Back up and restore

Two things are backed up, separately.

Database, with a dump taken inside the PostgreSQL container so the password never leaves it. The dump holds password hashes, so create it readable by you only:

```
(umask 077; podman compose exec -T postgres pg_dump --username hail --format custom hail > hail-$(date +%F).dump)
```

Restore over the database of this or a fresh installation, with the server stopped:

```
podman compose stop server
podman compose exec -T postgres pg_restore --username hail --dbname hail --clean --if-exists < hail-2026-12-05.dump
podman compose up --detach server
```

The key encryption key, `secrets/kek`, is copied to a place that is not the backup of the dumps. Without it the SIP passwords and relay key stored in the database cannot be opened and the server will not start. Check a restore with `podman compose --profile tools run --rm -T cli keys check`.

## 8. Upgrade and key rotation

Upgrade. Migrations run at start under a database lock, and release N's schema works with release N-1's binary, so replicas can be replaced one by one. Take a backup first, because a downgrade is a restore.

```
cd deploy
sed -i 's|^HAIL_IMAGE=.*|HAIL_IMAGE=docker.io/globalartltd/hail-server:CHANGE_ME_TO_THE_NEW_TAG|' .env
podman compose pull server
podman compose up --detach server
```

The tag is set in `.env`, not in the shell: compose reads `HAIL_IMAGE` from there, and the next `up` keeps the new tag. Check with `podman compose ps` that the server runs the new image.

Rotate the key encryption key. Data keys are re-wrapped, data is not re-encrypted, and every step can be repeated.

```
cd deploy
mv secrets/kek secrets/kek_previous
./make-secrets.sh ./secrets kek
podman compose --file compose.yaml --file compose.rotation.yaml up --detach server
podman compose --file compose.yaml --file compose.rotation.yaml --profile tools run --rm -T cli keys rotate
podman compose --file compose.yaml --file compose.rotation.yaml --profile tools run --rm -T cli keys status
```

`keys status` still names the old key on its `previous key encryption keys` line, because it is still configured. What matters are the `wraps` lines: the old key must not appear there as `(previous)` or `(not configured)`, and the line ending in `(current)` must carry all the secrets. When that holds, drop the previous key and go back to the plain file:

```
podman compose up --detach server
rm -f secrets/kek_previous
```

Keep the old key in the backup until the next database backup has been taken under the new one.

## 9. Install with Quadlet

The units in `deploy/quadlet/` run the same two containers under systemd and use Podman secrets instead of files. These steps are for a rootless user with lingering enabled (`loginctl enable-linger <user>`); a system-wide install uses `/etc/containers/systemd/` and `/etc/hail/server.env`, runs every command as root with `systemctl` instead of `systemctl --user`, and needs the `EnvironmentFile=` line of `hail-server.container` changed to `/etc/hail/server.env`, because `%h` in a system unit is root's home. The units start at boot by themselves (`WantedBy=default.target`, with lingering for a rootless user).

```
mkdir -p ~/.config/containers/systemd ~/.config/hail
cp deploy/quadlet/*.network deploy/quadlet/*.volume deploy/quadlet/*.container ~/.config/containers/systemd/
cp deploy/quadlet/server.env.example ~/.config/hail/server.env
```

Edit `~/.config/hail/server.env` (public URL, trusted proxies) and the `Image=` line of `hail-server.container`. Create the secrets as files first, load them into Podman, and delete the files except the key backup:

```
deploy/make-secrets.sh ~/hail-secrets
podman secret create hail-postgres-password ~/hail-secrets/postgres_password
podman secret create hail-database-url ~/hail-secrets/database_url
podman secret create hail-kek ~/hail-secrets/kek
```

Start PostgreSQL, which also creates the networks and the volume. Then create the first administrator with a one-shot container on the same network, from the one-time password as a temporary secret, and start the server:

```
systemctl --user daemon-reload
systemctl --user start hail-postgres.service
podman secret create hail-admin-password ~/hail-secrets/admin_password
podman run --rm --network hail-backend \
  --read-only --cap-drop ALL --security-opt no-new-privileges \
  --env HAIL_DATABASE_URL_FILE=/run/secrets/database_url --env HAIL_SECRETS_KEK_FILE=/run/secrets/kek \
  --secret hail-database-url,target=database_url,uid=65532,mode=0400 \
  --secret hail-kek,target=kek,uid=65532,mode=0400 \
  --secret hail-admin-password,target=admin_password,uid=65532,mode=0400 \
  "$HAIL_IMAGE" admin init --email admin@example.com --password-file /run/secrets/admin_password
podman secret rm hail-admin-password
systemctl --user start hail-server.service
systemctl --user status hail-server.service
```

Set `HAIL_IMAGE` in the shell to the same image as the `Image=` line. After the first sign-in, delete `~/hail-secrets/admin_password`; keep a copy of `~/hail-secrets/kek` apart from the host (section 7) and delete the other files, since the values now live in Podman's secret store.

Backups and rotation under Quadlet follow sections 7 and 8 with different commands, which were not run for this guide. Dump with `podman exec hail-postgres pg_dump --username hail --format custom hail`. To rotate the key, create a second Podman secret from the old key (`podman secret create hail-kek-previous <file>`), add `Secret=hail-kek-previous,type=mount,target=kek_previous,uid=65532,gid=65532,mode=0400` and `Environment=HAIL_SECRETS_PREVIOUS_KEKS_FILES=/run/secrets/kek_previous` to a drop-in of `hail-server.container`, replace `hail-kek` with the new key (`podman secret rm hail-kek` and `create` again), restart the unit, and run `keys rotate` and `keys status` in a one-shot container as for `admin init`.

The `.container` files carry the same hardening as the compose file; `scripts/check-deploy.py` checks both. `hail-server.service` waits for `hail-postgres.service`, which reports ready only after PostgreSQL's health check passes (`Notify=healthy`).

## 10. Third-party components

Hail's own code is MIT. Hail modifies none of the components below and links none of them with GPL code of its own.

**Rust dependencies of `hail-server`.** The image carries the Rust crates of the Linux build (`cargo tree -p hail-server -e normal --features console-embed --target x86_64-unknown-linux-gnu` on a Linux host, `Cargo.lock` as locked). The features other workspace members enable do not count, and the crates of other targets (Windows, WebAssembly, UEFI) are left out. The list is an upper bound only in one respect: it includes proc macros and their dependencies, which run at build time only. `cargo deny check` runs in CI with the allow-list in `deny.toml`: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, MPL-2.0, CC0-1.0, Unlicense, 0BSD.

**Licence texts.** MIT, BSD and Apache-2.0 require the copyright notice and the licence text to travel with every copy. `THIRD_PARTY_LICENSES_SERVER.md` in the repository root holds them for every Rust crate and npm package of the server image: the licence and notice files of each package, grouped by identical text, each group with the list of packages (name, version, authors) it belongs to. The image carries it, with Hail's own `LICENSE`, as read-only root-owned files (mode 0444) in `/usr/share/doc/hail/`, and the server answers with the same text at `/console/licenses.txt` (plain text, no sign-in needed). Read it from a running installation with:

```
curl --silent http://127.0.0.1:8080/console/licenses.txt
```

The image build fails if the file is missing. A crate whose published archive has no licence file takes its text from `third_party/license-texts/`, listed with its upstream source, pinned to a commit, in `third_party/license-fallbacks.tsv`.

Regenerate the file after a change of `Cargo.lock` or `pnpm-lock.yaml`, with the toolchain and `pnpm install --frozen-lockfile` in place:

```
scripts/gen-third-party-licenses.py
```

It writes `THIRD_PARTY_LICENSES_SERVER.md` and `THIRD_PARTY_LICENSES_DESKTOP.md` (the desktop app, which is not part of the server image) and is deterministic: no dates, sorted, the same output on every machine. The generator resolves the dependencies of build-time proc macros as if the build host were the target, so a Mac and the Linux CI runner produce the same file. `scripts/gen-third-party-licenses.py --check` regenerates both in memory and fails if a file differs; the CI job `notices` runs it. The CI job `deploy-smoke` checks that the image carries the file as a 0444 file in `/usr/share/doc/hail/`, and the smoke test fetches `/console/licenses.txt`. `cargo deny --manifest-path crates/hail-server/Cargo.toml list --layout license` counts the graph for all targets and the development dependencies as well, so its totals are higher.

**Server image base.** `gcr.io/distroless/cc-debian12:nonroot`, pinned by digest in `Containerfile.server`. Source: https://github.com/GoogleContainerTools/distroless, packages from Debian 12 with sources at https://sources.debian.org/. The image carries these Debian packages, each with its licence text in `/usr/share/doc/<package>/copyright`:

| Package | Licence |
|---|---|
| `libc6` | GNU C Library, LGPL-2.1-or-later with other permissive parts |
| `libgcc-s1`, `libstdc++6`, `libgomp1`, `gcc-12-base` | GPL-3.0-or-later with the GCC Runtime Library Exception 3.1 |
| `libssl3` | OpenSSL 3.0, Apache-2.0 |
| `ca-certificates` | MPL-2.0 (certificate bundle), GPL-2.0-or-later (scripts) |
| `tzdata` | public domain |
| `netbase`, `base-files`, `media-types` | see the package copyright file |

The runtime libraries are dynamically linked system libraries, which is why the image is glibc based.

**PostgreSQL image.** `docker.io/library/postgres:17`, pinned by digest in `compose.yaml` and the Quadlet unit (17.12 on Debian 13 at the time of writing). Hail does not rebuild or redistribute it: your host pulls it from Docker Hub. PostgreSQL is under the PostgreSQL License (a permissive licence similar to MIT/BSD, source https://www.postgresql.org/ftp/source/); the image also holds `gosu` (Apache-2.0, https://github.com/tianon/gosu) and Debian packages, each with its licence in `/usr/share/doc/<package>/copyright`. Image build files: https://github.com/docker-library/postgres.

**hail-edge image.** The optional edge (`edge/`, see `edge/README.md`) is Kamailio 6.0.9, GPL-2.0-or-later. Its image is the upstream `ghcr.io/kamailio/kamailio:6.0.9-trixie`, pinned by digest in `edge/Containerfile` and used unmodified: the build only adds Hail's MIT configuration files (`/etc/hail-edge/`) and Hail's `LICENSE` (`/usr/share/doc/hail-edge/`), runs no commands and links nothing with Kamailio. Kamailio's source is the release archive https://github.com/kamailio/kamailio/archive/refs/tags/6.0.9.tar.gz; the binaries in the image are the Debian packages `6.0.9+bpo13` from `deb https://deb-archive.kamailio.org/repos/kamailio-6.0.9 trixie main`, built by https://github.com/kamailio/kamailio-docker, and the other packages come from Debian 13 with sources at https://sources.debian.org/. The image carries the GPL-2 text at `/usr/share/common-licenses/GPL-2`, Kamailio's copyright file at `/usr/share/doc/kamailio/copyright` and each Debian package's licence in `/usr/share/doc/<package>/copyright`; its labels name the licence, the base digest and the source archive. Written offer: for at least three years after the Hail project last distributes a given `hail-edge` image, it will give anyone who asks a complete machine-readable copy of the corresponding source code of Kamailio and of every other GPL-licensed package in that image, on a medium customarily used for software interchange, for a charge no higher than the cost of making and sending the copy. Ask through https://github.com/GlobalArtInc/hail/issues and name the image digest.

**Admin console bundle.** The console in `console/dist` is embedded in the `hail-server` binary. Its production npm packages (`pnpm licenses list --prod` in `console/`, versions from `pnpm-lock.yaml`) are `react`, `react-dom`, `scheduler`, `react-router`, `@remix-run/route-pattern` and `cookie-es`, all MIT; their licence texts are in `THIRD_PARTY_LICENSES_SERVER.md`. `node scripts/check-npm-licenses.mjs` checks the licences of every npm package against the same allow-list as `deny.toml`. The build stage image `docker.io/library/node:24-bookworm-slim`, `pnpm` and the console's development packages (TypeScript, Vite and others) run only while the image is built and are not in it.

**Tools used by CI only, not shipped.** `podman-compose` (GPL-2.0-only, https://github.com/containers/podman-compose) runs the smoke test; Podman (Apache-2.0) and `jq` (MIT) are installed on the runner.

The native components of the desktop client (`baresip`, `re` and others) are listed in `THIRD_PARTY_NOTICES.md` in the repository root, and the Rust crates and npm packages of the desktop app in `THIRD_PARTY_LICENSES_DESKTOP.md`; none of them is part of the server image. `scripts/gen-third-party-notices.sh --check` checks the native list in CI.

## 11. The smoke test

`deploy/run-smoke.sh` is what CI runs (job `deploy-smoke` in `.github/workflows/ci.yml`), and what was used to check this guide:

```
HAIL_IMAGE=localhost/hail-server:local deploy/run-smoke.sh
```

It creates a throw-away secrets directory and a compose project of its own (`hail-smoke-<pid>`), so it does not touch a real installation, then: starts PostgreSQL, runs `admin init --password-file`, starts the server, runs `check-runtime.sh` (read-only filesystems, dropped capabilities, no secret in the environment, non-root user, no PostgreSQL port, 0400 secrets), runs `smoke.sh` (discovery answers 200 with the expected issuer, `/console/` answers 200 with the console index, `no-cache` and the content security policy, and the first script and stylesheet it references answer 200 as immutable with `text/javascript` and `text/css`, password sign-in through `/oauth/challenge` with the forced password change, code exchange at `/oauth/token`), stops both containers and checks that they exit with 0.

The end-to-end job (`.github/workflows/e2e.yml`, `scripts/e2e-tests.sh`) starts this same compose file in production mode, with the secrets generated at the start of the job and masked in the log, together with the lab Asterisk, seeds it through the admin API, and signs `hail-cli` in with a password, registers it, calls a SIPp peer and revokes the device; the steps are in `interop/README.md`. It adds only `interop/e2e/compose.yaml` to the compose file (the server joins the lab network); `deploy/compose.yaml` is unchanged.

Extension point: when `hail-cli` exists, point `HAIL_SMOKE_EXTRA` at an executable. After the curl sign-in `smoke.sh` runs it with the base URL and the user name as arguments and the path of a file with the current password in `HAIL_SMOKE_PASSWORD_FILE`. Its failure fails the test.

## 12. Checking SIP servers from the console

The SIP server form has a connection check (SERVER §6.2): the server itself resolves the PBX and sends `OPTIONS` and a password-less `REGISTER` over UDP, TCP and TLS. The server therefore needs outbound UDP and TCP to the PBX ports (5060, 5061 or the configured port) and working DNS; inside the container it uses the host's resolver configuration and the image's CA bundle. A check takes up to 15 seconds.

Two settings, in `[admin]` of the configuration file or in the environment:

```
HAIL_ADMIN_SIP_CHECK_PER_MINUTE=6
HAIL_ADMIN_SIP_CHECK_ALLOW_PRIVATE=false
```

`sip_check_per_minute` (1 to 60, default 6) is how many checks one administrator may start in any minute; an organisation runs at most two at once. By default the check refuses every loopback, private, link-local and other non-public address, including the cloud metadata address `169.254.169.254`, and reports it as blocked without sending anything.

Warning. `HAIL_ADMIN_SIP_CHECK_ALLOW_PRIVATE=true` switches that guard off: any administrator can then make the server send SIP requests to `127.0.0.1`, the metadata service and every private network the server can reach. Turn it on only for a lab installation whose PBX has a private address, never on a server in a cloud or on a shared network; the server logs a warning at every start while it is on.

## 13. Gravatar pictures

Users without a picture uploaded in the console can show their Gravatar picture instead (SERVER §7, Pictures). It is off by default and is one setting: `gravatar` in `[avatars]` of the configuration file, or `HAIL_AVATARS_GRAVATAR` in the server's environment. With compose, set it in `.env`; `compose.yaml` passes it to the server as `HAIL_AVATARS_GRAVATAR`:

```
HAIL_GRAVATAR=true
```

With Quadlet, set `HAIL_AVATARS_GRAVATAR=true` in `~/.config/hail/server.env`, which `hail-server.container` reads with `EnvironmentFile=`. Then recreate the server: `podman compose up --detach server` with compose, `systemctl --user restart hail-server.service` with Quadlet.

The server fetches the pictures itself and serves them to the apps; the apps never contact Gravatar and need no change. Turning it on is a data-sharing decision for the whole installation. Gravatar (Automattic) sees the server's IP address, the `User-Agent` `hail-server/<version>` and the SHA-256 hash of each active user's e-mail address: once a day per user while Gravatar answers, every 10 minutes while the fetches for that user fail, and again after the user's address changes. Hashes of corporate addresses can be reversed by guessing. Decide it for your organisation before you turn it on.

The server then needs outbound HTTPS to `gravatar.com` on port 443 and working DNS. In the compose file the server sits on the `edge` network, which has a route out. The certificate is checked against the image's CA bundle; if no CA certificate can be loaded, `serve` stops at startup with `cannot set up Gravatar`. The address is fixed in the server: no setting, request or answer from Gravatar can make the server fetch from another host, and redirects are not followed.

If outbound traffic must go through a proxy, give the server `HTTPS_PROXY`, and `NO_PROXY` for hosts that must bypass it. Neither `compose.yaml` nor the Quadlet unit sets them: add them as lines to `server.env` under Quadlet, or under `environment:` of the `server` service with compose. They apply to every outbound HTTPS request of the server, push notifications included. Only `http://` and `https://` proxy URLs work; with a `socks5://` URL every fetch fails. A password in the proxy URL ends up in the container's environment, so prefer a proxy that admits the server by its address. A proxy that inspects TLS needs its CA certificate in the server: mount a PEM file into the container and point `SSL_CERT_FILE` (or `SSL_CERT_DIR`) at it. Either one replaces the image's bundle for every connection the server checks against the system roots, so the file must hold every CA those connections need.

Each replica fetches at most 120 pictures a minute, four at a time, and pauses when Gravatar answers 429, so the first run after the switch is turned on takes about a minute per 120 users. A pass with failed fetches logs one warning with the counts and the kind of the first failure (for example `timed out` or `connection failed`, never an address or hash); failed users are retried after 10 minutes. While Gravatar is unreachable, users keep the picture already stored and the others show their initials. With the switch off again no Gravatar picture is shown; stored pictures stay in the database until the users are deleted.

## 14. The optional SIP edge and the database

The edge (`edge/README.md`) reads the Hail database as the role `hail_edge`, over TCP with TLS (`PGSSLMODE=verify-full`) and with the password of its `pgpass` secret. The PostgreSQL this guide installs cannot serve it as shipped: it publishes no port, sits on the internal network `hail-backend` (`backend` in compose) and does not turn TLS on, and `scripts/check-deploy.py` keeps these files that way. No file in `deploy/` connects the two, and such a setup has not been tested. Before the edge can start, the operator has to give the Hail database an address the edge host reaches (`listen_addresses`, on a private network where possible), TLS with a certificate for the host in `HAIL_EDGE_DB_URL`, and `pg_hba.conf` lines that admit `hail_edge` from the edge's address only, over TLS with `scram-sha-256`, and no other role from that address. The lines and the reasons for each are in `edge/README.md`, "Reaching the database". The database is then reachable from the edge host too, not only from the server's network (section 1).

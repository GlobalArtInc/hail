# Deploying the Hail server

This guide installs the Hail server and PostgreSQL 17 on one host with Podman, either with a compose file or with Quadlet units for systemd. Design background is in [SERVER.md](SERVER.md) section 10; this page is the runbook. Every command below was run against the files in `deploy/` with a locally built image. Three things were not run: pulling a published image (sections 3 and 8), traffic through a real reverse proxy (section 6), and the Quadlet variants of backup and key rotation (section 9).

All values in the examples that you must replace look like `hail.example.com`, `admin@example.com` or `CHANGE_ME_...`. Nothing in the repository is a real secret.

## 1. What is in `deploy/`

| File | Purpose |
|---|---|
| `Containerfile.server` | Builds the server image: Rust build stage, distroless `cc-debian12:nonroot` run stage, user `nonroot` (65532), no shell. |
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
- the PostgreSQL image is pinned by digest.

## 2. Requirements

- A Linux host with Podman and, for compose, a compose provider: `podman-compose` 1.6.0 and `docker-compose` 5.5 (through the Podman socket) were both used with Podman 6.1.4 on arm64, rootless. Quadlet needs Podman 5 or newer (`Notify=healthy`) and systemd. CI uses the Ubuntu runner's Podman, `podman-compose` 1.6.0 and x86_64.
- A DNS name and a TLS-terminating reverse proxy in front of the server (section 6). The server speaks plain HTTP on its API port.
- `openssl`, and `jq` and `curl` for the smoke test.

## 3. The image

Use the published image `docker.io/globalartltd/hail-server`, pinned to a release tag or a digest, never `latest`:

```
HAIL_IMAGE=docker.io/globalartltd/hail-server:CHANGE_ME_TO_A_RELEASE_TAG_OR_DIGEST
```

Or build it from a checkout. Use `--format docker`: the default OCI format drops the `HEALTHCHECK` instruction.

```
podman build --format docker --file deploy/Containerfile.server --tag localhost/hail-server:local .
```

## 4. Install with compose

```
cd deploy
cp env.example .env
```

Edit `.env`: set `HAIL_IMAGE`, `HAIL_PUBLIC_URL` (the public `https` URL clients will use; the server refuses an `http` URL except for localhost), `HAIL_ADMIN_EMAIL` and, if a proxy is in front, `HAIL_TRUSTED_PROXIES` (section 6). `.env` is ignored by git.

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

Stop with `podman compose stop server postgres`. The server gets 45 seconds (`stop_grace_period`): it reports not ready for `server.drain_secs` (5), then waits up to `server.shutdown_timeout_secs` (30) for requests in flight. A shorter timeout ends it with status 137 and cuts those requests off.

## 5. Development mode

`HAIL_DEV_MODE=1` creates a well-known `admin` account for trying Hail out on a laptop. It is for probes only: do not put it in `.env`, a unit or a compose override on a host that real users reach. The server records dev mode in discovery, console, logs, metrics and audit, binds it to loopback unless a second flag is set, and refuses to start in production mode while the development account exists (`admin reset-password` fixes that). Nothing in `deploy/` sets it.

## 6. Behind a reverse proxy

The proxy terminates TLS and forwards to `127.0.0.1:8080` (or the address in `HAIL_BIND` and `HAIL_PORT`). It must pass WebSockets and must not add an `Authorization` header: the admin API refuses every request that carries one, so Basic auth in front of the server cannot work.

Tell the server which proxies to trust, as a comma-separated CIDR list, in `.env`:

```
HAIL_TRUSTED_PROXIES=10.0.0.0/8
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
HAIL_IMAGE=docker.io/globalartltd/hail-server:CHANGE_ME_TO_THE_NEW_TAG
podman compose pull server
podman compose up --detach server
```

Set the new tag in `.env` rather than in the shell so the next `up` does not go back.

Rotate the key encryption key. Data keys are re-wrapped, data is not re-encrypted, and every step can be repeated.

```
cd deploy
mv secrets/kek secrets/kek_previous
./make-secrets.sh ./secrets kek
podman compose --file compose.yaml --file compose.rotation.yaml up --detach server
podman compose --file compose.yaml --file compose.rotation.yaml --profile tools run --rm -T cli keys rotate
podman compose --file compose.yaml --file compose.rotation.yaml --profile tools run --rm -T cli keys status
```

When `keys status` shows only the new fingerprint, drop the previous key and go back to the plain file:

```
podman compose up --detach server
rm -f secrets/kek_previous
```

Keep the old key in the backup until the next database backup has been taken under the new one.

## 9. Install with Quadlet

The units in `deploy/quadlet/` run the same two containers under systemd and use Podman secrets instead of files. These steps are for a rootless user with lingering enabled (`loginctl enable-linger <user>`); a system-wide install differs only in the directories (`/etc/containers/systemd/`, `/etc/hail/server.env`) and in running every command as root.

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

**Rust dependencies of `hail-server`.** The server binary statically links 303 crates (the dependency graph for all targets, `Cargo.lock` as of this guide). `cargo deny check` runs in CI with the allow-list in `deny.toml`: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, MPL-2.0, CC0-1.0, Unlicense, 0BSD. A crate offered under several licences appears under each in this count:

| Licence | Crates |
|---|---|
| MIT | 277 |
| Apache-2.0 | 229 |
| Unicode-3.0 | 21 |
| ISC | 6 |
| Unlicense | 5 |
| Zlib | 4 |
| BSD-3-Clause | 2 |
| BSL-1.0 (`ryu`, `whoami`, each also under MIT or Apache-2.0) | 2 |
| Apache-2.0 WITH LLVM-exception (`wasi`, WebAssembly only, also MIT or Apache-2.0) | 1 |
| LGPL-2.1-or-later (`r-efi`, UEFI targets only, also MIT or Apache-2.0) | 1 |

Regenerate the list, with every crate and its licence, from a checkout:

```
cargo deny --manifest-path crates/hail-server/Cargo.toml list --layout license
```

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

**Tools used by CI only, not shipped.** `podman-compose` (GPL-2.0-only, https://github.com/containers/podman-compose) runs the smoke test; Podman (Apache-2.0) and `jq` (MIT) are installed on the runner.

The native components of the desktop client (`baresip`, `re` and others) are listed in `THIRD_PARTY_NOTICES.md` in the repository root; they are not part of the server image.

## 11. The smoke test

`deploy/run-smoke.sh` is what CI runs (job `deploy-smoke` in `.github/workflows/ci.yml`), and what was used to check this guide:

```
HAIL_IMAGE=localhost/hail-server:local deploy/run-smoke.sh
```

It creates a throw-away secrets directory and a compose project of its own (`hail-smoke-<pid>`), so it does not touch a real installation, then: starts PostgreSQL, runs `admin init --password-file`, starts the server, runs `check-runtime.sh` (read-only filesystems, dropped capabilities, no secret in the environment, non-root user, no PostgreSQL port, 0400 secrets), runs `smoke.sh` (discovery answers 200 with the expected issuer, password sign-in through `/oauth/challenge` with the forced password change, code exchange at `/oauth/token`), stops both containers and checks that they exit with 0.

Extension point: when `hail-cli` exists, point `HAIL_SMOKE_EXTRA` at an executable. After the curl sign-in `smoke.sh` runs it with the base URL and the user name as arguments and the path of a file with the current password in `HAIL_SMOKE_PASSWORD_FILE`. Its failure fails the test.

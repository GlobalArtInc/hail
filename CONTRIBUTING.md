# Contributing to Hail

Hail is MIT licensed. Every contribution is accepted under that licence.

## Sign-off (DCO)

There is no CLA. Every commit must carry a `Signed-off-by` line certifying the
[Developer Certificate of Origin](https://developercertificate.org/):

```
git commit -s -m "feat(server): add discovery endpoint"
```

CI runs `.github/scripts/dco-check.sh` over every commit of a pull request and fails if one is not
signed off.

## Commits

Conventional Commits: `<type>(<scope>): <subject>`, for example `fix(core): reject empty realm`.
Commit messages, code, documentation and everything else in git are in English.

## Code rules

- No comments in code, in any language (Rust, TypeScript, YAML, TOML, shell). Names and structure
  carry the meaning. Only mandatory tool directives are allowed.
- User-visible strings go through i18n keys, never literals.
- No secret in any log, error message, panic text or test snapshot.
- Tests are proportional to the rule: one case per rule, including a boundary and a failure case.
- Dependencies must be under an allowed licence: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC,
  Zlib, Unicode-3.0, MPL-2.0, CC0-1.0, Unlicense, 0BSD. GPL, LGPL, AGPL, SSPL and BUSL are rejected
  by CI.
- A change of `Cargo.lock`, `apps/desktop/src-tauri/Cargo.lock` or `pnpm-lock.yaml` that changes what
  is shipped needs the licence files regenerated with `scripts/gen-third-party-licenses.py`.

## Containers

Podman only (`podman`, `podman compose`). Do not use Docker-specific features.

## Checks

CI runs exactly these; run them before opening a pull request.

Rust:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

TypeScript:

```
pnpm install --frozen-lockfile
pnpm lint
pnpm typecheck
pnpm test
pnpm licenses:check
python3 scripts/check-i18n.py
```

Licence texts and notices (needs the Rust toolchain and `pnpm install --frozen-lockfile`):

```
scripts/gen-third-party-licenses.py --check
scripts/gen-third-party-notices.sh --check
```

Commit sign-off:

```
.github/scripts/dco-check.sh origin/main..HEAD
```

## Desktop app

In `apps/desktop`:

- `pnpm tauri dev` runs the app on the real core.
- `VITE_BACKEND=mock pnpm dev` serves the UI on the mock backend with the development controls at
  `http://localhost:1420`, in any browser. Without `VITE_BACKEND=mock` the UI expects Tauri and fails in a
  plain browser.
- `pnpm test` sets `VITE_BACKEND=mock` itself. These scripts use POSIX shell syntax (macOS, Linux).

## Manual secret store tests

CI cannot reach the real OS secret stores, so these checks are run by hand (ADR-6).

Ignored tests in `hail-core`:

- Linux, Secret Service: needs `dbus-run-session` and `gnome-keyring`. The keyring password must not
  be empty: with an empty one no login keyring is created and the test fails with
  `NoDefaultCollection`. A temporary `XDG_DATA_HOME` keeps the test away from your own keyrings.

  ```
  export XDG_DATA_HOME="$(mktemp -d)" && mkdir -p "$XDG_DATA_HOME/keyrings"
  dbus-run-session -- sh -c 'printf hail-test | gnome-keyring-daemon --unlock --components=secrets >/dev/null && HAIL_TEST_SECRET_SERVICE=1 cargo test -p hail-core --lib -- --ignored a_running_secret_service_keeps_the_contract'
  ```

- Linux, Secret Service that fails to start: needs `dbus-daemon` on `PATH`. The test starts its own
  bus whose Secret Service activation runs `/bin/false` and expects `NoSecretService`.

  ```
  cargo test -p hail-core --lib -- --ignored a_secret_service_that_fails_to_start_is_unavailable
  ```

- macOS, data protection keychain: the test binary must be signed with a `keychain-access-groups`
  entitlement backed by a provisioning profile, which means an app-like bundle with an embedded
  profile. Unsigned and ad-hoc signed binaries get `MissingEntitlement`. Run the signed binary with
  `HAIL_TEST_KEYCHAIN=1` and `--ignored the_data_protection_keychain_keeps_the_contract_on_a_signed_build`.

- macOS, login keychain: in a desktop session with an unlocked login keychain run
  `HAIL_TEST_LOGIN_KEYCHAIN=1 cargo test -p hail-core --lib -- --ignored the_login_keychain_keeps_the_contract`.
  Afterwards `security find-generic-password -s dev.globalart.hail.test` finds nothing.

- macOS, locked keychain: needs a desktop session, because locking a file keychain blocks on a runner
  without a screen. The test makes its own temporary keychain and touches neither the login keychain
  nor the data protection keychain. Run
  `cargo test -p hail-core --lib -- --ignored a_locked_keychain_is_reported_as_locked`.

End-to-end checks once the sign-in screens (D2), `hail-cli` (C12) and packaging (D8) use the store:

1. `pnpm tauri dev` with no settings: sign-in works, the `Ephemeral` banner shows, after a restart the
   app asks to sign in again, and Keychain Access has no item whose service starts with
   `dev.globalart.hail`.
2. `HAIL_SECRET_STORE=login-keychain pnpm tauri dev`: sign-in survives a restart; Keychain Access shows
   an item under `dev.globalart.hail.dev` whose account is `{kind}.{32 hex digits}`; after a rebuild
   macOS asks for access to it. Clean up with `security delete-generic-password -s dev.globalart.hail.dev`
   until it finds nothing.
3. `hail-cli` with and without `--secret-store login-keychain`: the JSON names the backend, and without
   the flag it is `ephemeral` with the reason `missing_entitlement`.
4. The D8 build on a clean Mac: the backend is the data protection keychain and sign-in survives a
   restart.
5. Before D8: an App ID with the keychain sharing capability and a Developer ID provisioning profile
   carrying `keychain-access-groups` exist in Apple Developer.

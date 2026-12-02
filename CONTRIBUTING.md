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
```

Commit sign-off:

```
.github/scripts/dco-check.sh origin/main..HEAD
```

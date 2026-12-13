# Releasing Hail for macOS

This runbook covers the macOS packages: a notarised DMG, a notarised PKG, and a signed update manifest for the Tauri updater, all built by `.github/workflows/release.yml`; section 10 covers the Mac App Store build that `.github/workflows/testflight.yml` uploads to TestFlight. Signing keys exist only as GitHub Actions secrets of the `release` environment; nothing secret is in the repository, and `scripts/release/release_tool.py check` fails CI if a minisign secret key or an Apple signing file is committed.

What was checked without the real keys: the workflow and the scripts pass `actionlint` and `shellcheck`, the static checks and their unit tests pass, and the dry run (section 5) was built locally for `aarch64-apple-darwin`. Signing with a Developer ID, notarisation, stapling, Gatekeeper on a clean Mac, the keychain entitlement in a signed build and the update signature against a real key have not been run; section 7 lists them as the owner's checks for the first release.

## 1. Decisions

| What | Decision |
|---|---|
| Minimum system | macOS 14.0. Hail needs WebKit 17, which macOS 14 ships. The one place to change it is `bundle.macOS.minimumSystemVersion` in `apps/desktop/src-tauri/tauri.conf.json`: Tauri writes it into `LSMinimumSystemVersion` and passes it to the compilers as `MACOSX_DEPLOYMENT_TARGET`; the release check fails if this page names another version. |
| Architectures | One universal binary (`universal-apple-darwin`, Apple silicon and Intel): one DMG, one PKG, one update archive, and both `darwin-aarch64` and `darwin-x86_64` in `latest.json` point at it. Two builds would double the notarisation and the artifacts for no gain to the user. |
| Bundle identifier | `dev.globalart.hail`, also the PKG identifier. |
| Installers | `scripts/release/installers.sh` builds the DMG with `hdiutil` (the app and a link to `/Applications`) and the PKG with `pkgbuild` and `productbuild` (installs into `/Applications`, never relocated to another copy of Hail). Tauri's own DMG bundler is not used: it rebuilds the app bundle, while the app must be signed, notarised and stapled before it goes into the DMG, the PKG and the update archive. |
| Signing | Tauri builds the bundle with `--no-sign`; `scripts/release/sign-app.sh` signs it with the hardened runtime, a secure timestamp and the entitlements below, then checks the signature, the runtime flag and that the signed entitlements equal the rendered file. |
| Updates | `scripts/release/updater.sh` packs the stapled app as `Hail_<version>_universal.app.tar.gz`, signs it with `tauri signer sign` (minisign, Ed25519, bound to the version), checks the signature with `minisign` against `plugins.updater.pubkey` in `tauri.conf.json`, and writes `latest.json`. The draft release carries both; once published, `https://github.com/GlobalArtInc/hail/releases/latest/download/latest.json` is the stable manifest URL. |
| Publishing | The workflow only creates a **draft** GitHub release. A person publishes it after the checks in section 7. |

## 2. Entitlements and the keychain

`apps/desktop/src-tauri/macos/Hail.entitlements` is a template; the release check allows exactly these keys:

| Key | Value | Why |
|---|---|---|
| `com.apple.security.device.audio-input` | `true` | The hardened runtime blocks the microphone without it. `Info.plist` carries `NSMicrophoneUsageDescription` for the permission prompt. |
| `com.apple.security.network.client` | `true` | Outgoing connections (sign-in, provisioning, SIP). |
| `keychain-access-groups` | `$(AppIdentifierPrefix)dev.globalart.hail` | The data protection keychain (ADR-6, C2) only serves a binary with this entitlement. |
| `com.apple.application-identifier` | `$(AppIdentifierPrefix)dev.globalart.hail` | macOS accepts a restricted entitlement such as `keychain-access-groups` only when the signature also claims the app identifier of the embedded provisioning profile. |
| `com.apple.developer.team-identifier` | `$(TeamIdentifier)` | Same reason. |

There is no `com.apple.security.application-groups` and no weakening of the hardened runtime: no `allow-jit`, `allow-unsigned-executable-memory`, `disable-library-validation`, `allow-dyld-environment-variables` or `get-task-allow`. The app has no JIT, loads no plug-ins, and the vendored baresip and libre are linked statically, so none of them is needed.

Xcode would fill in `$(AppIdentifierPrefix)` and `$(TeamIdentifier)`; here `release_tool.py entitlements` does it at signing time from the provisioning profile: the team id comes from the profile, which must be a Developer ID profile for `dev.globalart.hail` that grants `keychain-access-groups` covering `<TEAM>.dev.globalart.hail` (Apple's profiles grant `<TEAM>.*`). `sign-app.sh` copies the profile into the bundle as `Contents/embedded.provisionprofile` before signing. Without the profile, a signature carrying these entitlements is refused at launch, so the dry run drops the three restricted keys and signs ad-hoc; a dry-run build therefore has no keychain and, by ADR-6, keeps secrets in memory only.

The core names the access group in every data protection keychain query (`kSecAttrAccessGroup`): it reads the `keychain-access-groups` entitlement of the running binary and takes the entry `<TEAM>.dev.globalart.hail`; a binary without it (unsigned, ad-hoc, `cargo test`) names no group and, as before, gets no data protection keychain.

## 3. One-time setup

Create the environment first: GitHub, Settings, Environments, `release`. The secrets below are environment secrets of `release`, so a pull request or a branch build cannot read them. Set each one from a file or a pipe with `gh secret set NAME --env release`, never as a command-line argument, then delete the local exports.

The environment protection is the only thing between a person with write access and the signing keys, and it is required, not optional. A tag run takes `release.yml` and every script under `scripts/release/` from the tagged commit, not from `main`: anyone who can push a branch and a `v*` tag pointing at it can rewrite those files and receive all eight secrets, the Developer ID certificate, the notary key and the updater private key, and one leaked updater key lets them ship code to every installed app. The deployment policy "selected tags `v*`" only filters ref names, which such a tag satisfies. So:

1. Under deployment branches and tags choose selected tags and add `v*`.
2. Add required reviewers: the people who may release, at least one of whom is not the one tagging, and turn on *Prevent self-review*. Do not allow administrators to bypass the protection.
3. A reviewer approves only after checking that the tagged commit is on `main` (`git fetch origin && git merge-base --is-ancestor <commit> origin/main`). Both the `mode` and the `release` job reference the environment, so each run asks for two approvals, one after the other. Neither is a formality: a rewritten workflow reads the secrets in whichever job a reviewer lets through, so the commit is checked before the first approval.
4. In Settings, Rules, Rulesets add a tag ruleset for `refs/tags/v*` that restricts creation, update and deletion to the release maintainers (the bypass list), so a pushed `v*` tag already comes from a known person.

| Secret | Content |
|---|---|
| `MACOS_CERTIFICATES_P12` | Base64 of one `.p12` holding both the Developer ID Application and the Developer ID Installer identity (certificate and private key). |
| `MACOS_CERTIFICATES_P12_PASSWORD` | The password chosen when exporting that `.p12`. |
| `MACOS_PROVISIONING_PROFILE` | Base64 of the Developer ID provisioning profile for `dev.globalart.hail`. |
| `NOTARY_API_KEY_P8` | Base64 of the App Store Connect API key file `AuthKey_<id>.p8`. |
| `NOTARY_API_KEY_ID` | The key id of that API key. |
| `NOTARY_API_ISSUER_ID` | The issuer id shown above the keys list in App Store Connect. |
| `TAURI_SIGNING_PRIVATE_KEY` | The content of the updater private key file written by `tauri signer generate`. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The password of that key. |

The workflow builds a release only when all eight are present, a dry run when none is, and fails when only some are.

One limit to know: the release job installs the npm and Cargo dependencies and runs their install and build scripts on the same runner, as the same user, before it imports the certificates. Those scripts never see a secret in their own environment, but a background process one of them left running keeps running through the signing steps and, as the same user on macOS, can read:

- the temporary keychain and its decoded files (`profile.plist`, the `.p12` for the moment before it is imported, the notary `.p8` while `notarytool` runs);
- the environment of the steps that hold secrets: `MACOS_CERTIFICATES_P12` and its password in the keychain step, `NOTARY_API_KEY_P8` and the key ids in both notarisation steps, `TAURI_SIGNING_PRIVATE_KEY` and its password in the update step;
- the command lines of the signing tools: the `.p12` password passed to `security import -P` and the keychain password passed to `security set-key-partition-list -k`.

GitHub masks the stored secret values in the log, but not what such a process sends elsewhere, and not the decoded `.p8` or `.p12`. Building in one job that installs the dependencies and signing in another that installs nothing and takes the unsigned app as an artifact would close this; it is an open decision and not done yet.

**Certificates.** As the Account Holder, in Certificates, Identifiers & Profiles create a *Developer ID Application* and a *Developer ID Installer* certificate (or in Xcode, Settings, Accounts, Manage Certificates). In Keychain Access select both identities under My Certificates, export them together as `hail-signing.p12` with a strong password, then:

```sh
base64 -i hail-signing.p12 | gh secret set MACOS_CERTIFICATES_P12 --env release
gh secret set MACOS_CERTIFICATES_P12_PASSWORD --env release
rm hail-signing.p12
```

The second command prompts for the value. GitHub's macOS runners carry Apple's intermediate certificates; if signing fails with an incomplete chain, export the `.p12` with the *Developer ID Certification Authority* certificate included.

**App ID and provisioning profile.** In Identifiers register an explicit macOS App ID `dev.globalart.hail` (no extra capability is needed for the keychain group). In Profiles create a *Developer ID* profile for macOS with that App ID and the Developer ID Application certificate, download it, check it and store it:

```sh
security cms -D -i Hail_Developer_ID.provisionprofile | plutil -p - | grep -A3 -E 'keychain-access-groups|application-identifier|ExpirationDate'
base64 -i Hail_Developer_ID.provisionprofile | gh secret set MACOS_PROVISIONING_PROFILE --env release
```

A profile lives for years but not forever, and it is tied to the certificate: renew it together with the certificate and update the secret. `signing-setup.sh` stops the release when the Developer ID Application certificate in the `.p12` is not one of the profile's `DeveloperCertificates`, because such an app is signed and notarised but refused at launch.

**Notarisation key.** In App Store Connect, Users and Access, Integrations, App Store Connect API, Team Keys, create a key with the *Developer* role. The `.p8` downloads only once.

```sh
base64 -i AuthKey_ABC123DEFG.p8 | gh secret set NOTARY_API_KEY_P8 --env release
gh secret set NOTARY_API_KEY_ID --env release
gh secret set NOTARY_API_ISSUER_ID --env release
rm AuthKey_ABC123DEFG.p8
```

**Updater key.** Generate the minisign key pair once, with a password, on a trusted machine:

```sh
cd apps/desktop
pnpm tauri signer generate -w ~/.tauri/hail-updater.key
gh secret set TAURI_SIGNING_PRIVATE_KEY --env release < ~/.tauri/hail-updater.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --env release
```

Put the content of `~/.tauri/hail-updater.key.pub` into `plugins.updater.pubkey` in `apps/desktop/src-tauri/tauri.conf.json` and commit it; the release refuses to start while that value is empty. Keep the private key and its password in an offline backup, then delete the local copy: installed apps accept updates only under this key, so losing it means users must reinstall by hand, and a leaked key lets whoever can also place a manifest at the update URL ship code to every installed app.

## 4. Releasing a version

1. Raise the version in `apps/desktop/src-tauri/Cargo.toml` (and `Cargo.lock`) and in `apps/desktop/package.json`; merge it to `main`.
2. Tag the merge commit and push the tag: `git tag -s v0.2.0 -m "Hail 0.2.0" && git push origin v0.2.0`. The tag must equal the app version with a `v` in front (`v1.2.3` or `v1.2.3-rc.1`). The new version must be higher than every published one: the workflow does not compare it with earlier releases.
3. Approve the two environment deployments as described in section 3. The workflow runs: `mode` reads which secrets exist; `release` checks the tag and the updater key, builds the universal app before any secret reaches the runner, imports the certificates into a temporary keychain, signs, notarises and staples the app, builds and signs the DMG and the PKG, notarises and staples both, runs the Gatekeeper checks, signs the update archive and writes `latest.json`, and removes the keychain even when a step failed; `publish` uploads everything to a draft release.
4. Check that a draft release for the tag appeared. A run that ends green with only the warning "No signing secrets in the release environment" built a dry run and published nothing: the environment has no secrets.
5. Do the checks in section 7 with the files from the draft.
6. Publish the draft. A tag with a suffix (`v1.2.3-rc.1`) is published with *Set as a pre-release* and never as the latest release. Only the highest published version may be the latest release: a fix for an older line is published without *Set as the latest release*, because GitHub would otherwise make the newer-dated, lower release the latest. From the moment a release is the latest, `releases/latest/download/latest.json` serves it to every installed app.

## 5. Dry run

Pull requests that touch the workflow, `scripts/release/`, `apps/desktop/src-tauri/`, `apps/desktop/package.json`, the crates the app links (`crates/` except `hail-server`), `third_party/`, the root `Cargo.toml`, `Cargo.lock` or `rust-toolchain.toml`, a manual run (`workflow_dispatch`), and a tag pushed while the `release` environment has no secrets all run the `dry-run` job: the same build, an ad-hoc signature without the restricted entitlements, an unsigned DMG and PKG, the dry-run checks, and a `hail-dry-run` artifact kept for seven days. It never reads a secret, never notarises and never creates a release; the release check enforces this. The artifact is for looking at the bundle: macOS will refuse to open it from a download until the quarantine flag is removed.

Locally, on a Mac with the toolchain:

```sh
HAIL_RELEASE_TARGET=aarch64-apple-darwin scripts/release/build-app.sh /tmp/hail-dry
scripts/release/sign-app.sh dry-run /tmp/hail-dry/Hail.app
scripts/release/installers.sh dry-run /tmp/hail-dry/Hail.app /tmp/hail-dry "$(python3 scripts/release/release_tool.py version)"
scripts/release/verify.sh dry-run /tmp/hail-dry/Hail.app /tmp/hail-dry/*.dmg /tmp/hail-dry/*.pkg
python3 scripts/release/release_tool.py check
python3 -m unittest discover -s scripts/release/tests
```

`release_tool.py check` needs PyYAML.

## 6. Pieces

| File | Job |
|---|---|
| `scripts/release/mode.sh` | Release when all eight secrets are present, dry run when none is, failure otherwise. |
| `scripts/release/build-app.sh` | `tauri build --no-sign --bundles app` for the target, copies `Hail.app` out; with `HAIL_PREVIEW_KEYCHAIN=1` builds the preview of section 9 as `Hail-preview.app`, and in both cases checks the build kind of the bundle. |
| `scripts/release/signing-setup.sh` | Decodes the profile and checks it, creates a temporary keychain with a random masked password, imports the `.p12`, finds exactly one Application and one Installer identity of the profile's team, and checks that the profile lists the Application certificate. |
| `scripts/release/sign-app.sh` | Renders the entitlements, embeds the profile, signs (Developer ID or ad-hoc), verifies. |
| `scripts/release/notarize.sh` | `notarytool submit --wait` with the API key written to a temporary file, prints the log on failure, staples, validates. |
| `scripts/release/installers.sh` | DMG and PKG, signed in a release. |
| `scripts/release/verify.sh` | `codesign --verify --deep --strict`, `spctl --assess` for the app, the DMG and the PKG, `stapler validate`, `pkgutil --check-signature`, the PKG install location. |
| `scripts/release/updater.sh` | Update archive, signature, check against the public key, `latest.json`. |
| `scripts/release/signing-cleanup.sh` | Deletes the keychain and the decoded files. |
| `scripts/release/preview.py` | The preview marker (section 9): `release_tool.py build-kind` and `refuse-preview`, and the rules that keep the `preview-keychain` feature off. |
| `scripts/release/release_tool.py` | Helpers for the scripts, and `check`, the static rules CI runs on every push. |

The static rules: the entitlements are exactly the template above; `tauri.conf.json` keeps the identifier, the minimum system stated here, the hardened runtime, and a public (never secret) updater key; secrets appear only in a step's `env` under their own name, never in a `run` line, a job or workflow `env`, or an action input; no shell tracing; no script line prints a secret, and no script or step reads the whole environment (`printenv`, `env`, `set`, `export -p`, `declare`, `compgen`, `ps`, `environ`, `getenv`); a secret is decoded only into a temporary file, and no line reads or copies that file except the tool that needs it; the checks that make a release safe stay in place and in order (`spctl`, `stapler validate` and `pkgutil --check-signature` in `verify.sh`, `minisign -V` before `latest.json` in `updater.sh`, the keychain deletion in `signing-cleanup.sh`, the hardened runtime and the profile comparison in `sign-app.sh`); the release job calls the scripts in the order build, keychain, sign, notarise, installers, notarise, verify, update, clean up; the rendered entitlements, in both modes, equal the reviewed set; the dry run reads no secret, uses no release script and signs only ad-hoc; the release job builds before the first secret, removes the keychain in an `always()` step after the last one, and only `publish` may write, only as a draft; only reviewed actions are used, each pinned to an exact `vX.Y.Z`, and every checkout sets `persist-credentials: false`; pull requests run the dry run for every path that goes into the app; no tracked file holds a minisign secret key or a `.p12`, `.p8` or provisioning profile; the `preview-keychain` feature is only declared in `Cargo.toml`, never turned on by default, by another feature or by `tauri.conf.json`, the release workflow never mentions it or `HAIL_PREVIEW_KEYCHAIN`, and `sign-app.sh release`, `notarize.sh`, `installers.sh release`, `verify.sh release`, `updater.sh`, `sign-mas.sh` and `verify-mas.sh` keep their refusal of a preview build (section 9).

## 7. Checks on a clean Mac (owner, first release and after any change here)

Use a Mac (or a fresh user account on a Mac) that never had Hail or its keys, on macOS 14, and one on the newest macOS; one of them with an Intel CPU if available. Download the files from the draft release with a browser so they carry the quarantine flag.

1. `spctl --assess --type open --context context:primary-signature -vv Hail_<v>_universal.dmg` says `accepted` and `source=Notarized Developer ID`; `xcrun stapler validate` passes for the DMG and the PKG.
2. Open the DMG, drag Hail to Applications, start it: no Gatekeeper warning beyond the usual "downloaded from the internet" confirmation. `spctl --assess -vv /Applications/Hail.app` says `Notarized Developer ID`.
3. `codesign -d --entitlements - --xml /Applications/Hail.app` shows the five entitlements with the real team id; `codesign -dv /Applications/Hail.app` shows `flags=0x10000(runtime)`.
4. Turn the network off and start Hail again: it still opens (the stapled ticket).
5. Remove the app, install the PKG by double-click: no warning, Hail lands in `/Applications`. `pkgutil --check-signature` names the Developer ID Installer certificate.
6. Sign in, quit, start again: the session survives, and the app does not report the in-memory secret store (ADR-6, once C2 is in). `security find-generic-password -s dev.globalart.hail` finds nothing, because the item lives in the data protection keychain, not in the login keychain. The system asks for the microphone on the first call.
7. Check `latest.json` from the draft: the version, both platforms, the URL of the archive in this release; `minisign -V` with the public key from `tauri.conf.json` accepts the archive.
8. Automatic update, once the app links the updater (not in this slice): install the previous version, publish the new one, and see the app offer and apply it.

## 8. Rollback

Before publishing: delete the draft release and the tag (`git push --delete origin v0.2.0`), fix, tag again.

After publishing: the updater only moves forward, so a bad release is fixed by a new version with a higher number. To stop the bad one from spreading meanwhile, edit the release back to a draft (or delete its `latest.json` asset); `releases/latest/download/latest.json` then serves the previous published release again, and its version is not newer than what updated users run, so they stay where they are until the fix.

A leaked key: for the Developer ID certificate, ask Apple Developer Support to revoke it and agree which existing builds stay valid, then create a new certificate and profile and update the secrets. For the updater key, generate a new pair and ship a release signed with the old key that carries the new public key; the next release is then signed with the new key. Rotate `NOTARY_API_KEY_*` by revoking the key in App Store Connect.

## 9. Preview build with the login keychain

Until the Developer ID certificate and the provisioning profile exist, no build can use the data protection keychain: an ad-hoc signed app keeps its secrets in memory (the warning banner with `Reason: missing_entitlement`) and asks for the sign-in at every start. A preview build lets the owner use the app meanwhile. **It is not a release**: never notarise it, publish it, put it in a store or give it to users.

What it changes. The Cargo feature `preview-keychain` of `apps/desktop/src-tauri` is off by default and in no other feature, and the app does not compile with it together with the store feature `mas`; nothing in CI turns it on, and `release_tool.py check` fails if `Cargo.toml` or `tauri.conf.json` turns it on or `release.yml` mentions it. Built with it, the app takes its secret store from `SecretStoreChoice::from_env_preferring_login_keychain` in the debug and in the release profile:

| `HAIL_SECRET_STORE` | Preview build | Any other build (unchanged) |
|---|---|---|
| unset | the login keychain | `auto` |
| `memory` | memory | memory in a debug build, `auto` in a release build |
| `auto` | `auto`: the data protection keychain, so in memory with `missing_entitlement` for an ad-hoc build | `auto` |
| `login-keychain` | the login keychain | the login keychain in a debug build, `auto` in a release build |
| anything else | the app does not start the core (`failed`) | the same in a debug build, `auto` in a release build |

The app then shows the info banner "Development keychain in use" instead of the warning, and the snapshot carries `secretStore.backend` `login_keychain` with no `reason`. An app opened from Finder does not see variables set in a shell, so a preview opened from Finder uses the login keychain.

How it differs from a release:

- The secrets (refresh tokens, SIP passwords) are generic-password items of the service `dev.globalart.hail.dev` in the user's file-based login keychain (ADR-6), protected by the login keychain password and the item's access list, not by a Developer ID signature and the `keychain-access-groups` entitlement. The release app never reads them.
- The access list names the app by its code signature. An ad-hoc signature changes with every build, so after each new build macOS asks again whether `hail-desktop` may use the item: enter the login password and click **Always Allow** (**Allow** grants this one access, and macOS asks again at the next one).
- The app is ad-hoc signed and not notarised: macOS opens a build made on the same Mac, but refuses a copy downloaded from elsewhere.

Building, on a Mac with the toolchain (the same steps as the dry run of section 5):

```sh
HAIL_PREVIEW_KEYCHAIN=1 HAIL_RELEASE_TARGET=aarch64-apple-darwin scripts/release/build-app.sh /tmp/hail-preview
scripts/release/sign-app.sh dry-run /tmp/hail-preview/Hail-preview.app
scripts/release/installers.sh dry-run /tmp/hail-preview/Hail-preview.app /tmp/hail-preview "$(python3 scripts/release/release_tool.py version)"
scripts/release/verify.sh dry-run /tmp/hail-preview/Hail-preview.app /tmp/hail-preview/*-preview.dmg /tmp/hail-preview/*-preview.pkg
```

The results are `Hail-preview.app`, `Hail_<version>_universal-preview.dmg` and `Hail_<version>_universal-preview.pkg`; both installers hold `Hail-preview.app`, so it sits next to a released `Hail.app` in `/Applications`. `verify.sh` prints that the build is a preview. The preview has the same bundle identifier, data directory and `tel:`/`sip:` handlers as `Hail.app`, and the single-instance plugin keys on the identifier: quit one of the two before opening the other, or the second launch only activates the running copy.

The marker. The feature compiles the bytes `dev.globalart.hail.build=preview-keychain` into the executable; no other build contains them. `release_tool.py build-kind <app>` prints `preview` when any file of the bundle holds them and `release` otherwise, and fails on a bundle without an executable. The name of a file is never trusted. `build-app.sh` deletes a bundle whose kind is not the one it was asked for (a preview build without the marker, or a release build with it); `sign-app.sh release`, `notarize.sh` for an app, `installers.sh release`, `verify.sh release`, `updater.sh`, and the store scripts `sign-mas.sh` and `verify-mas.sh` stop on a preview build before they sign, submit or write anything (`release_tool.py refuse-preview`), and `release_tool.py check` fails if one of these refusals is removed. To look at an installed app:

```sh
python3 scripts/release/release_tool.py build-kind /Applications/Hail-preview.app
LC_ALL=C grep -a -c dev.globalart.hail.build=preview-keychain /Applications/Hail-preview.app/Contents/MacOS/hail-desktop
```

Checks by hand (owner; this session had no login keychain and no window server, so they have not been run):

1. Build and install as above, open Hail-preview from Finder: the blue info banner "Development keychain in use" is shown, not the warning "Hail can't keep your sign-in on this Mac".
2. Sign in. When macOS asks whether `hail-desktop` may use the keychain, enter the login password and click **Always Allow**.
3. Quit with Cmd+Q (closing the window keeps the app running), open it again: the session is still there and no sign-in screen appears.
4. `security find-generic-password -s dev.globalart.hail.dev` lists an item (without `-g` or `-w` it does not print the secret).
5. Build again, install, open: macOS asks once more; **Always Allow**, and the session is still there.

Going back to the in-memory store: start the preview from Terminal with `HAIL_SECRET_STORE=memory /Applications/Hail-preview.app/Contents/MacOS/hail-desktop`, or install a build made without `HAIL_PREVIEW_KEYCHAIN`. Moving to the release: sign out in the preview, delete `Hail-preview.app`, and remove the leftover items with `security delete-generic-password -s dev.globalart.hail.dev`, repeated until it finds nothing.

## 10. TestFlight (Mac App Store)

Every push to `main` goes to TestFlight by itself (owner's decision, 08.12.2026): `.github/workflows/testflight.yml` starts on the push, whatever the commit changed and whatever `ci` says, builds the store version of Hail, signs it, checks it and uploads it to App Store Connect. Nobody approves the run. A red `ci` does not stop the upload: a broken commit on `main` still reaches TestFlight, so check `ci` before a build goes to testers. The store build is a separate product from the DMG: it lives in the App Sandbox, has no Tauri updater (the App Store updates it), and never goes into a GitHub release.

What was checked without the real keys: the workflow and the scripts pass `actionlint`, `shellcheck` and `release_tool.py check`; the scripts are tested with stand-in tools (`verify-mas.sh` on unsigned bundles with a missing sandbox, an extra entitlement, the updater, no profile, another team; `upload-testflight.sh` in both modes; `sign-mas.sh` with a certificate that does not match its pinned hash, no identity of the team, a profile without the signing certificate, and the keychain search list on and off a hosted runner; `mas-cleanup.sh` when `security` cannot delete the keychain). A signed build, `productbuild`, `altool`, the sandbox at run time and the keychain in the store build have not been run; the list at the end of this section is for the owner.

### At Apple

| What | Value | Expires |
|---|---|---|
| App ID | `dev.globalart.hail`, explicit, team `3SH4SZ8M32` | no |
| App Store Connect record | "Hail Softphone" (the name "Hail" is taken), Apple ID `6844159819`, one record for macOS and, from stage 2, iOS (Universal Purchase) | no |
| Certificates | *Apple Distribution* (signs the app) and *3rd Party Mac Developer Installer* (signs the package) | 07.12.2027 |
| Provisioning profile | "Hail Mac App Store", type Mac App Store, for `dev.globalart.hail` and the Apple Distribution certificate; grants `com.apple.application-identifier` `3SH4SZ8M32.dev.globalart.hail`, `com.apple.developer.team-identifier` `3SH4SZ8M32`, `keychain-access-groups` `3SH4SZ8M32.*` | 07.12.2027 |
| App Store Connect API key | "Hail CI", role App Manager | never; revoke it when it leaks |

### The `testflight` environment

GitHub, Settings, Environments, `testflight`: deployment branches limited to `main`, no required reviewers. Set each secret from a file or a pipe (`gh secret set NAME --env testflight`), never as an argument.

| Secret | Content |
|---|---|
| `MAS_APP_CERT_P12` | Base64 of the `.p12` with the Apple Distribution certificate and its private key. |
| `MAS_INSTALLER_CERT_P12` | Base64 of the `.p12` with the 3rd Party Mac Developer Installer certificate and its private key. |
| `MAS_CERT_PASSWORD` | The password of both `.p12` files. |
| `MAS_PROVISIONING_PROFILE` | Base64 of `Hail_Mac_App_Store.provisionprofile`. |
| `ASC_API_KEY_P8` | Base64 of `AuthKey_<id>.p8` of the "Hail CI" key. |
| `ASC_KEY_ID` | The key id of that key. |
| `ASC_ISSUER_ID` | The issuer id shown above the keys list. |

| Variable | Value |
|---|---|
| `APPLE_TEAM_ID` | `3SH4SZ8M32`; the profile, the signature and the package must all name it. |
| `APPLE_BUNDLE_ID` | `dev.globalart.hail`; the upload refuses any other value. |
| `APPLE_APP_ID` | `6844159819`, passed to `altool --apple-id`. |
| `BUILD_NUMBER_OFFSET` | Optional, default 0; see the build number below. |

### What a run does

1. `decide` (Linux, no environment, no secret, `actions: read`) runs only in `GlobalArtInc/hail`, on `refs/heads/main`, for a push or a manual run. It checks that the commit is reachable from `origin/main`. The commit of a push is the tip of the push (`github.sha`); when one push brings several commits, the last one is built. A manual run always builds. A push builds unless the last upload already contains the commit; the reason goes into the job summary. The last upload is the newest successful run named `TestFlight upload <sha>` whose job `build, sign and upload` succeeded (the job is named so on purpose: `decide` looks for that name); with none, it builds. So a manual run and a push of the same commit do not upload it twice, and an older build never goes out under a higher build number.
2. `testflight` (macOS, environment `testflight`) checks the commit is on `main` again and checks it out, builds without any secret (`build-mas.sh`: universal binary, `--features mas`, the overlay `tauri.mas.conf.json`, the build number as `CFBundleVersion`, `ITSAppUsesNonExemptEncryption` = `false` added to `Info.plist`), then:
   - `sign-mas.sh` refuses a preview build, decodes the profile and checks it (store profile, macOS, not expired, the app id, the team equals `APPLE_TEAM_ID`, the keychain group covered), downloads Apple's WWDR intermediates G3, G4, G5 and G6, Apple Root CA and Apple Root CA - G3 and checks each against its SHA-256 pinned in the script before any keychain exists (the identities may come from any of these intermediates, so the chain has to be in the temporary keychain), creates a temporary keychain with a random masked password outside the keychain search list (if `security create-keychain` adds it, the previous list is put back at once), imports both `.p12`, and on a GitHub-hosted runner only (`GITHUB_ACTIONS=true` and `RUNNER_ENVIRONMENT=github-hosted`) puts it first in the user's search list in front of the previous entries, because there `codesign --keychain` did not find the identity in a keychain outside that list and stopped with `no identity found` (the first run, 07.12.2026); the previous list is put back when the script ends, whatever the outcome, before the keychain is deleted, and on a developer's Mac or a self-hosted runner the search list is never changed; it then finds exactly one Apple Distribution and one installer identity of the team, checks the profile lists that Apple Distribution certificate, embeds the profile as `Contents/embedded.provisionprofile` with mode 644, signs any nested executable with `app-sandbox` and `inherit` only and then the app with the store entitlements, checks the signature, builds `Hail_<version>_mas.pkg` with `productbuild --component … /Applications --timestamp` and checks its signature; the files it adds to the bundle are written with umask 022, because `productbuild` keeps their modes and installs them as `root:wheel`, while the secrets stay in a directory of mode 700; the keychain and the decoded files are removed when the script ends, whatever the outcome;
   - `verify-mas.sh` refuses a preview build and checks the signed entitlements are exactly the store set with the real team, nested executables inherit the sandbox, the signature is Apple Distribution of the team, the embedded profile is a valid store profile of the same team, `Info.plist` holds the bundle id, the version, the build number, `LSMinimumSystemVersion` from `tauri.conf.json`, the business category and the microphone text, `ITSAppUsesNonExemptEncryption` as the boolean `false` and no updater key, both architectures, no updater marker in the binary, every file and folder of the bundle readable by everyone (and executable where the owner may run it), and the package is signed by the installer certificate of the team and installs `dev.globalart.hail` into `/Applications`;
   - `upload-testflight.sh` writes the API key as `AuthKey_<id>.p8` (mode 600) into a temporary directory that `altool` finds through `./private_keys` and `API_PRIVATE_KEYS_DIR`, never under the home directory, runs `xcrun altool --validate-app`, and for an upload `xcrun altool --upload-package … -t macos --apple-id --bundle-id --bundle-version --bundle-short-version-string`; the key id and the issuer id are replaced by `***` in the logs; with `--dry-run` it only validates;
   - an `always()` step (`mas-cleanup.sh`) deletes the keychain, the profile and the key directory again (the files go even when `security` cannot delete the keychain) and fails if any is left; the summary shows the version, the build number and the upload result; `testflight-logs` (the verify and `altool` logs, no package, no secret) is kept for seven days.

Every action in the workflow is pinned to a commit, because the job holds the signing and upload secrets and has no reviewer: `actions/checkout` v7.0.1 `3d3c42e5aac5ba805825da76410c181273ba90b1`, `pnpm/action-setup` v6.1.1 `73e46992e05b19abd31f2f3c20e0e7370d762115`, `actions/setup-node` v7.2.0 `8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce`, `actions/upload-artifact` v7.0.2 `cf430e030ddbb5b0abf93d22962f4752f3646cd9`, `Swatinem/rust-cache` v2.9.3 `d1527c8f67ef9af357290475d4af4b0fab8f12e0`. The cache keeps the Cargo registry and the build of `apps/desktop/src-tauri` (both targets, baresip included) under its own key `testflight-mas`, separate from `ci`, so a run does not compile everything again; it is restored before the build and saved at the end of a successful run on `main` only, and holds no secret, because the keychain, the profile and the API key live under `$RUNNER_TEMP`. To move to a newer version, read its changes, take the commit of its tag (`git ls-remote https://github.com/<owner>/<action> refs/tags/<tag> 'refs/tags/<tag>^{}'`, the peeled line for an annotated tag) and update this list with it.

One run at a time (`concurrency: testflight` without `cancel-in-progress`): a running build and upload is never interrupted, and uploads go out in order. GitHub keeps only one waiting run in the group, so a newer run, automatic or manual, replaces a waiting one: with A running and B and C arriving, B is cancelled and C is built. Nothing is lost: `decide` sees that the last upload, A, does not hold C, so C is built, under a higher build number than A, and it holds the commits of B. A manual run that was replaced has to be started again. A failed run leaves nothing behind on the runner and nothing half-uploaded: App Store Connect only keeps a build whose upload finished.

**Build number.** `CFBundleVersion` is the run number of `testflight.yml` plus the offset (the manual input `build_number_offset`, otherwise `BUILD_NUMBER_OFFSET`, otherwise 0); App Store Connect refuses a number it has already seen for the app. A new run, also of the same commit, gets a new number. Re-running a run whose upload went through reuses its number and is refused; start a new run instead. If the workflow is ever recreated and the run numbers start again, set `BUILD_NUMBER_OFFSET` above the last uploaded build. The version (`CFBundleShortVersionString`) is the app version from `tauri.conf.json`/`Cargo.toml` and must be one to three numbers, so a pre-release version such as `1.2.3-rc.1` stops the run.

**Running it by hand.** Actions, `testflight`, Run workflow, branch `main`. Leave *upload* on to send the build to TestFlight; turn it off to build, sign, verify and validate only (the run name is then `TestFlight check <sha>`, and it does not count as the last upload). There is no approval to give: the environment has no reviewers. If reviewers are added later, the run waits for one of them on the `testflight` job.

### How the store build differs from the DMG

| | DMG and PKG (`release.yml`) | TestFlight (`testflight.yml`) |
|---|---|---|
| Cargo feature | none | `mas`: the secret store is always `Auto`, whatever `HAIL_SECRET_STORE` says; `mas` with `preview-keychain` does not compile, and `sign-mas.sh` and `verify-mas.sh` refuse a preview build (section 9) |
| Config | `tauri.conf.json` | plus `tauri.mas.conf.json`: no `plugins.updater`, `bundle.macOS.entitlements` names the store template, category business |
| Updates | Tauri updater (once linked), signed `latest.json` | the App Store; the build has no updater configuration, and the updater stays out of the app (`tests/config.rs`) |
| Signature | Developer ID Application, hardened runtime, notarised and stapled | Apple Distribution, hardened runtime, App Store review instead of notarisation; the package is signed with the 3rd Party Mac Developer Installer certificate |
| Entitlements | `macos/Hail.entitlements` | `macos/Hail.mas.entitlements`, see below |
| Keychain | data protection keychain through the Developer ID profile | the same keychain through the store profile; the group `3SH4SZ8M32.dev.globalart.hail` is in every query |

The store entitlements, exactly (the release check refuses any other key, any `com.apple.security.cs.*`, `get-task-allow` or `temporary-exception.*`):

| Key | Why |
|---|---|
| `com.apple.security.app-sandbox` | The App Store takes only sandboxed apps. |
| `com.apple.security.network.client` | Sign-in, provisioning, SIP, TLS. |
| `com.apple.security.network.server` | baresip binds UDP sockets for SIP and RTP and receives on them; the browser sign-in listens on `127.0.0.1` for the redirect. |
| `com.apple.security.device.audio-input` | The microphone; `NSMicrophoneUsageDescription` is in `Info.plist`. |
| `com.apple.security.files.user-selected.read-write` | Exporting diagnostics to the file the user picks in the save panel. |
| `com.apple.application-identifier`, `com.apple.developer.team-identifier`, `keychain-access-groups` | The data protection keychain, as in section 2; `release_tool.py` fills in the team from the profile. |

What else the app touches, checked against the sandbox: data, history and logs live under `app_data_dir`, which in the sandbox is the app's container; `tel:`, `sip:`, `sips:` and `callto:` links arrive as Apple events, which the sandbox allows. Three things are not covered by these entitlements and are left as they are, for the owner to decide after the first TestFlight build (none of them widens the sandbox here):

- the single-instance plugin uses a socket under `/tmp`, which the sandbox denies; Hail then starts without it, and macOS itself keeps one copy of an app open from Finder, the Dock or a link;
- the browser sign-in starts `/usr/bin/open <url>`, which runs inside the sandbox;
- the diagnostics export checks that the parent folder of the chosen file exists before it writes the file.

### Export compliance and testers

The store build declares `ITSAppUsesNonExemptEncryption` as `false` in `Info.plist`. That is a statement that Hail uses only encryption exempt from the export rules: the standard TLS of the operating system for the server and for SIP, and standard SRTP for media, and nothing of its own (no home-made cipher, no cryptography beyond those protocols). The owner decided this on 08.12.2026. App Store Connect therefore no longer asks about export compliance for a build, and no build waits with *Missing Compliance*.

`build-mas.sh` inserts the key into the unsigned `Hail.app` with `plutil -insert ITSAppUsesNonExemptEncryption -bool NO`, checks with `plutil -extract … raw` that it reads `false`, and only then does `sign-mas.sh` seal the bundle (the signature covers `Info.plist`, so the key cannot be added later). `verify-mas.sh` refuses a bundle where the key is missing, `true` or not a boolean (the string `NO` is refused too). The key is only in the store build: the Developer ID build and the dry run DMG do not carry it, and the release check refuses the key in any other script, in `tauri.conf.json`, in `tauri.mas.conf.json` and in `src-tauri/Info.plist`. The key `ITSEncryptionExportComplianceCode` stays refused.

To withdraw the statement: remove the `plutil` lines from `build-mas.sh`, put the key back into `FORBIDDEN_INFO_KEYS` in `mas.py` in place of the presence check, update `REQUIRED` in `script_rules.py` and the tests (`test_build_mas.py`, `test_verify_mas.py`), and answer the questions in App Store Connect for each build again: open the build, *Manage*, answer the questions about the encryption Hail uses (TLS for the server and SIP, SRTP for media), save.

The statement does not cover a country with its own rules. France, for instance, wants a declaration or an authorisation for some cryptography even where the US rules exempt it. If Hail is to be distributed there, or the owner learns that a country needs more, the path is different: the key `ITSAppUsesNonExemptEncryption` is `true`, App Store Connect asks the questions, and the build carries `ITSEncryptionExportComplianceCode` (the code Apple issues after it has the documents: the self-classification report and, where a country requires it, its declaration). That needs a new decision of the owner and a change of the checks above, which refuse that code today.

To test the build: App Store Connect, the app, TestFlight, Internal Testing: create a group, add people who have an App Store Connect role, and add the build. Testers install the TestFlight app from the Mac App Store and get Hail from there. A build appears in TestFlight some minutes after the upload, once Apple has processed it.

### Renewing and revoking

The certificates and the profile expire on 07.12.2027; the run stops with "profile: expired" or with the certificate not in the profile. Before that, as the Account Holder: create a new Apple Distribution and a new Mac Installer Distribution (3rd Party Mac Developer Installer) certificate, edit the "Hail Mac App Store" profile to use the new Apple Distribution certificate and download it, export each identity as a `.p12` with one strong password, and replace the secrets:

```sh
base64 -i hail-mas-app.p12 | gh secret set MAS_APP_CERT_P12 --env testflight
base64 -i hail-mas-installer.p12 | gh secret set MAS_INSTALLER_CERT_P12 --env testflight
gh secret set MAS_CERT_PASSWORD --env testflight
base64 -i Hail_Mac_App_Store.provisionprofile | gh secret set MAS_PROVISIONING_PROFILE --env testflight
rm hail-mas-app.p12 hail-mas-installer.p12
```

A leaked API key: App Store Connect, Users and Access, Integrations, App Store Connect API, Team Keys, revoke "Hail CI", create a new App Manager key, and set `ASC_API_KEY_P8`, `ASC_KEY_ID` and `ASC_ISSUER_ID` again. A leaked certificate: revoke it in Certificates, Identifiers & Profiles, create a new one, renew the profile and the secrets as above. The same limit as in section 3 applies: the dependencies installed in the job run before the secrets arrive, but a process they leave behind runs as the same user through the signing and upload steps.

The iOS app joins the same App Store Connect record in stage 2; until then the record has only the macOS platform.

### Checks for the owner (first TestFlight build and after any change here)

1. The merge that brings `testflight.yml` to `main` starts the first run by itself, the moment it is pushed and without waiting for `ci`: there is no earlier upload, so it builds and uploads at once, and `altool --upload-package` is first tried for real there, before any manual run with *upload* off. Set the `testflight` environment up before that merge. Watch that run: it is green, the summary shows the version and the build number, `testflight-logs` holds `verify.log`, `validate.log` and `upload.log` without the key id or the issuer id, and the build appears in App Store Connect after processing; answer the export compliance. If it fails, fix the cause and run the workflow by hand with *upload* off until it is green, then with *upload* on. Nothing it can do is irreversible: the upload either fails or leaves a build waiting with *Missing Compliance*.
2. Install Hail from TestFlight on a Mac with macOS 14 and on the newest macOS, Apple silicon and, if available, Intel.
3. `codesign -d --entitlements - --xml /Applications/Hail.app` shows exactly the store entitlements with team `3SH4SZ8M32`; there is no update item and no update check in the app.
4. Sign in through the browser: the browser opens, the redirect reaches Hail, the account is provisioned. If the browser does not open or the redirect never arrives, that is the second open point above.
5. First call: macOS asks for the microphone once; the call has audio both ways.
6. Quit and start Hail again: the session survives and there is no "Hail can't keep your sign-in" banner (the data protection keychain works in the store build).
7. Open a `tel:` link with Hail running and with Hail quit; export diagnostics into Documents and into Desktop.
8. Start Hail twice from Terminal with `open -n`: note what happens (the single-instance point above).
9. `plutil -extract ITSAppUsesNonExemptEncryption raw /Applications/Hail.app/Contents/Info.plist` prints `false`, and App Store Connect shows the build without *Missing Compliance*.

### iOS (`testflight-ios.yml`)

The iPhone build has its own workflow, `.github/workflows/testflight-ios.yml`. It never starts on a push: only Actions, `testflight-ios`, Run workflow, branch `main`, in `GlobalArtInc/hail`. It runs in the same `testflight` environment, one run at a time in its own group `testflight-ios`, with the same pinned actions and its own cache key `testflight-ios`. The build number is the run number of `testflight-ios.yml` plus the offset, as above (the same input and the same `BUILD_NUMBER_OFFSET`); if App Store Connect refuses a number as already used, start a run with a larger offset.

It uses the Apple Distribution identity of `MAS_APP_CERT_P12` and `MAS_CERT_PASSWORD`, one more secret and no installer certificate:

| Secret | Content |
|---|---|
| `IOS_PROVISIONING_PROFILE` | Base64 of the "Hail iOS App Store" profile: type App Store for iOS, `dev.globalart.hail`, the Apple Distribution certificate of `MAS_APP_CERT_P12`. |

1. `scripts/ios-core.sh` builds the Rust core for the device with `HAIL_IOS_ALLOW_SCDYNAMICSTORE=1`, then `build-ios.sh` builds the unsigned Release app for `generic/platform=iOS` with the build number; no secret is in the environment of either step.
2. `sign-ios.sh` downloads the same Apple WWDR intermediates and roots as `sign-mas.sh` and checks each against the same pinned SHA-256 before any secret is decoded. It creates a keychain with a random password in a directory of mode 700 under `$RUNNER_TEMP` and imports those certificates and then the `.p12` into it; the passwords reach `security` on its standard input, never as an argument, and the three secrets leave the environment right after. On a developer's Mac or a self-hosted runner every `security` and `codesign` call runs with `HOME` set inside that directory, so the user's search list and default keychain are never written; on a GitHub-hosted runner only (`GITHUB_ACTIONS=true` and `RUNNER_ENVIRONMENT=github-hosted`) the calls keep the runner's `HOME` and the keychain leads the search list while signing, for the reason given for `sign-mas.sh` above, and the previous list is put back before the keychain is deleted, whatever the outcome. Either way the script fails if the search list or the default keychain differ at the end. It decodes the profile with `security cms -D -k` into that keychain (without `-k` the certificates of the message would go into the default keychain), checks it (iOS, App Store, not expired, team equals `APPLE_TEAM_ID`, grants the four entitlements below), picks the identity whose SHA-1 is among the profile's certificates, embeds the profile, signs `Hail.app` with exactly `application-identifier`, `com.apple.developer.team-identifier`, `get-task-allow` = `false` and `beta-reports-active` = `true` (no keychain group, no hardened runtime, `--timestamp=none`), checks the signature and packs `Hail_<version>_ios.ipa` (`Payload/Hail.app` only). Apple's own signature on the profile is decoded but not checked: the profile is trusted as a secret of the environment.
3. `verify-ios.sh` checks the `.ipa`: the bundle id, version and build number, `MinimumOSVersion` 17.0, `iphoneos`, iPhone only, `ITSAppUsesNonExemptEncryption` = `false`, arm64, no `.pem`, no nested frameworks or plug-ins, the privacy manifest and the app icon, the signature, exactly those entitlements, the signing certificate in the embedded profile of the team, and no `SCDynamicStore*` import. While the core still resolves SRV records through `SCDynamicStore` (until slice I3c), this last check fails and no build is uploaded.
4. `upload-testflight-ios.sh` validates and uploads the `.ipa` with `-t ios`, like the macOS script; with *upload* off it only validates. `ios-cleanup.sh` runs always, deletes a left keychain with the same `HOME` the signing used, and fails if a signing or key directory or a signing keychain in the search list is left. `testflight-ios-logs` keeps the logs for seven days.

What was checked without the real keys: the scripts with a self-signed identity in a throw-away keychain and a profile signed with it, stand-in Apple certificates, the search list on and off a hosted runner through stand-in `security` and `codesign` wrappers, and `altool` with a stand-in `xcrun`. Not run: the real certificate and its chain to Apple's WWDR intermediate (on a Mac the throw-away keychain is outside the search list, so whether `codesign` builds that chain there is unproven; when it cannot, the script says so), the real profile, `altool` against App Store Connect, and the workflow on a hosted runner. The steps for a build from a Mac are in `apps/ios/README.md`.

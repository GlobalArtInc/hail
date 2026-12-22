# Hail: design overview and client

Hail is an open-source (MIT) business softphone with a server that every organisation deploys
itself. A user installs the app, enters the address of their organisation's server, signs in with
whatever method that server offers, and receives ready-to-use SIP accounts. One installation serves one
organisation. Hail works with any standards-compliant SIP PBX (Asterisk, FreeSWITCH, Kamailio,
OpenSIPS, hosted PBXs). Hail is not a PBX and not a hosted service.

- `FEATURES.md`: feature inventory and priorities.
- `DESIGN.md` (this file): system overview, client architecture, client security, network, UX, owner
  decisions.
- `SERVER.md`: server, authentication, provisioning, push, deployment.
- `ROADMAP.md`: stages, slicing, test strategy, app-store publication.
- `I18N.md`: interface languages, catalogues, fallback, how to add a key or a language.

## 1. System overview

```
 Hail app (macOS, iOS, ...) ──HTTPS (REST + WebSocket)──▶ Hail server ──▶ PostgreSQL
        │      ▲                                              │   │
        │      └── push (APNs/FCM) ◀── push relay (publisher) ◀┘   └── upstream IdPs (stage 3)
        │
        ├──SIP/TLS + SRTP──▶ organisation's PBX                          (desktop, default)
        └──SIP/TLS + SRTP──▶ Hail edge (Kamailio) ──SIP──▶ PBX           (iOS, Android; optional for desktop)
```

Everything except the push relay runs on the organisation's own infrastructure. The relay is run by
the publisher of the store apps (the project owner) because only the publisher holds the APNs and FCM
keys for those apps (SERVER S-ADR-5).

Principles:

1. **Telephony never depends on server uptime.** A client with a cached profile and stored SIP
   credentials keeps registering and calling while the Hail server is down, for a policy-defined
   grace period (default 7 days). The server is a control plane only; media never passes through it.
2. **The server provisions, the PBX authorises calls.** Policies are enforced by an open-source client
   and can be bypassed by a modified build. Anything that must be enforced (who may call where, record
   or not) is enforced by the PBX or the edge. The admin console says this next to every policy.
3. **One protocol per concern.** SIP for telephony, OAuth 2 for sign-in, one REST API for everything
   else. No proprietary SIP extensions.
4. **Standards over vendor features.** Every client feature must work against a plain Asterisk with
   default PJSIP settings, or be declared optional in the profile.
5. **Server methods, client flows.** The client implements sign-in *flows*, not identity providers, so
   a server can add OIDC, LDAP or TOTP without a client release (§4).

## 2. Architecture decisions

### ADR-1. SIP and media stack: baresip + libre, wrapped by a Rust core

**Decision.** The client SIP/media engine is baresip with libre (both BSD-3-Clause), built from
vendored sources and driven through FFI from a Rust core crate. Module set for stage 1: `g711`,
`g722`/`libg722`, `opus`, `srtp`, `stun`, `turn`, `mwi`, `webrtc_aec`, and the platform audio driver
(`coreaudio` on macOS, `audiounit` on iOS; `wasapi`, `pulse`/`pipewire`, `alsa`, `aaudio` with their
platforms in stage 3). `ice` comes in stage 3, video modules (`vp8`, H.264) in stage 3.

**Why.**
- License: BSD-3 is compatible with an MIT project and with App Store distribution. baresip states
  BSD-3 in its repository (checked 2026-12-02).
- Completeness: one codebase already covers SIP over UDP/TCP/TLS/WebSocket, SDES-SRTP, DTLS-SRTP,
  ICE/STUN/TURN, MWI, presence, conferencing primitives, and audio drivers for every Hail platform,
  including iOS (`audiounit`) and Android (`aaudio`, `opensles`). The Android app baresip-studio ships
  it on phones. No comparable public evidence was found for iOS with CallKit, which is why stage 1
  contains a feasibility spike (ROADMAP X1).
- Interop: years of production use against Asterisk, FreeSWITCH and Kamailio. A new SIP UA would
  spend its first year rediscovering PBX quirks (digest variants, re-INVITE glare, early media,
  REFER/NOTIFY handling, TCP connection reuse).

**Rejected.**
- pjproject: GPL-2.0-or-later or a paid commercial licence (pjsip.org/licensing). Linking GPL code is
  excluded by the project rule in ADR-2; the commercial licence conflicts with open source.
- Sofia-SIP: LGPL-2.1 (excluded by the same rule for statically linked mobile builds), signalling only,
  development has largely stalled.
- Pure Rust stacks: `rsipstack` (0.6, transaction/dialog layers, TLS/WS) and `rsiprtp` (audio-only
  UA, no consent freshness yet) are promising but unproven against heterogeneous PBXs; `ezk` could
  not be assessed. Revisit after stage 3 for the server-side edge, not for the client.
- libwebrtc / webrtc-rs / str0m with SIP over WebSocket: WebRTC media requires ICE + DTLS-SRTP on the
  far end; most PBX trunks and desk phones speak plain RTP or SDES-SRTP. Would force a gateway into
  every deployment.

**Codec licensing.**

| Codec | Ship? | Reason |
|---|---|---|
| Opus, G.711, G.722 | Yes | Royalty-free; BSD / public-domain implementations |
| iLBC, GSM | Stage 4, optional | BSD implementations exist; low demand |
| G.729 | No | Patents expired 2017, but bcg729 is GPL-3.0 (or commercial). PBX transcodes |
| VP8 | Stage 3 | libvpx BSD + Google patent grant |
| H.264 | Stage 3 | Desktop: Cisco's OpenH264 binary downloaded at runtime (Cisco covers royalties only for its own binary, which Hail does not redistribute). iOS/Android: OS hardware codec (VideoToolbox, MediaCodec). Never compile OpenH264 from source into Hail |
| AAC, AMR, aptX | No | Patent pools; not needed for SIP calling |
| FFmpeg `avcodec` module | No | LGPL/GPL mix and bundled patent-encumbered codecs |

ZRTP (`gzrtp` module, GNU ZRTP C++ library) is deferred to stage 4 and only if its licence passes the
no-GPL-linking rule.

### ADR-2. Project licensing: MIT for everything (owner decision, 2026-12-02)

**Decision.** Every part of Hail is MIT: apps, client core, protocol crate, `hail-cli`, server, admin
console, push relay, edge configuration, deployment files. No CLA. Commits carry a DCO sign-off
(`Signed-off-by`), checked by CI.

**Consequences the owner accepted.**
- MIT has no explicit patent licence (Apache-2.0 §3 has one). A contributor could in theory assert a
  patent on their own contribution; the DCO sign-off records provenance, which is why it stays
  mandatory even though no relicensing is planned.
- Anyone may run a closed, modified Hail server as a hosted service or publish a closed rebranded app.
  The AGPL alternative that prevented this was rejected by the owner.

**Dependency compatibility.** Linked into Hail binaries, all compatible with MIT distribution:
baresip and libre (BSD-3, SRTP is libre's own), Opus (BSD-3), libvpx (BSD-3), webrtc-audio-processing
(BSD-3), OpenSSL 3 (Apache-2.0; its notice is shipped), Tauri (MIT/Apache-2.0), UniFFI (MPL-2.0,
used unmodified; file-level copyleft only), Rust crates under MIT/Apache/BSD/ISC. Not linked and not
redistributed: Cisco's OpenH264 binary (downloaded by the user's machine from Cisco under Cisco's
licence). PostgreSQL and coturn are referenced as upstream images.

**Kamailio (GPL-2.0-or-later) in the edge.** It runs as a separate process in its own container and is
never linked with Hail code; Hail talks to it over SIP, HTTP and the database views it reads. Hail's fixed
configuration and control code stay MIT. Because the `hail-edge` image redistributes Kamailio binaries, the
project meets GPL §3 for that image: the Containerfile copies Hail's configuration onto the unmodified
upstream Kamailio image pinned by digest, the image carries `org.opencontainers.image.licenses` and
source-URL labels, and the deployment guide's "third-party components" page names Kamailio, its licence,
where its exact source is obtained, and the written source offer.

**CI gate (mandatory).** No GPL, LGPL, AGPL, SSPL or BUSL code in anything Hail links:
`cargo deny check licenses` with an allow-list (MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib,
MPL-2.0, Unicode-3.0, CC0-1.0, 0BSD) on every Rust workspace; `pnpm licenses list` checked against the
same list for the desktop app and the console; a REUSE-style licence manifest for `third_party/`
vendored C code, checked by script. The edge image is outside the linking gate and documented as
above.

**Rejected.** Apache-2.0 + AGPL-3.0 split (previous proposal; owner chose MIT); GPL client (App Store
conflict); source-available licences (not open source).

### ADR-3. Client structure: shared Rust core, Tauri desktop, native mobile shells

**Decision.**
- `hail-core` (Rust): auth client, provisioning sync, account manager, SIP engine wrapper, call model,
  audio device management, network monitoring, storage, diagnostics. Owns all state; UIs are views
  over its event stream.
- Desktop: Tauri 2 + React + TypeScript, one app for macOS, Windows, Linux. macOS ships in stage 1;
  Windows and Linux in stage 3 from the same code base, adding only their audio, keychain, URI and
  packaging slices.
- Mobile: native shells, Swift/SwiftUI on iOS (stage 2) and Kotlin/Compose on Android (stage 3),
  calling the core through UniFFI-generated bindings.

**Why.**
- Same stack as the owner's Finch Mail (Tauri 2 + Rust + React); reuse of build, signing and update
  experience.
- On mobile the hard part is not the UI but the lifecycle: PushKit must report a call to CallKit
  inside the push callback or iOS kills the app and eventually stops delivering pushes; Android needs
  ConnectionService / Jetpack Core-Telecom, full-screen intents and audio focus. These are native APIs
  with synchronous contracts; a cross-platform UI layer would sit between them and the core and add a
  third runtime without removing native code.
- The core's event-driven API is identical for both bindings, so business logic is written once.

**Rejected.** Tauri mobile (plugin model too thin for CallKit/PushKit audio-session handover today);
Flutter / React Native (extra runtime, native telephony code needed anyway); native desktop UIs (three
UI codebases for no user-visible gain).

Core internals:
- The SIP engine runs on one dedicated thread that owns the libre main loop. Commands enter through a
  libre message queue; events leave through a bounded channel. No other thread touches baresip
  objects. This is the only concurrency boundary in the core and gets the strictest review.
- The call model is a pure reducer over engine events (no I/O, no threads), so it is unit-testable
  with recorded event sequences.
- Async runtime: Tokio for HTTP, WebSocket and timers.
- The core builds for Linux from stage 1 because `hail-cli` and the interop tests run in Linux CI;
  only the Linux *desktop app* waits for stage 3.

### ADR-4. Platform order: server first, then macOS, then iOS (owner decision, 2026-12-02)

**Decision.**
- Stage 1: the complete server, plus the macOS app with the chain "server address → sign-in → account
  → call", plus a feasibility spike "baresip on iOS with CallKit".
- Stage 2: iOS, with everything iOS needs to receive calls while closed: the edge, the push relay,
  TURN, and network-change handling.
- Stage 3: Windows, Linux, Android, additional sign-in methods and the rest of the former v1.
- Stage 4: the former v2.

**Why this order works technically.** The server and the core carry the full contracts from stage 1
(discovery with the complete method list, device and push fields in the protocol, credential modes),
so later stages add implementations, not breaking changes. iOS moving to second place pulls the edge
and the relay forward: they were planned for v1 alongside Android and are now on the stage 2 critical
path. The biggest unknown (baresip under CallKit's audio session on iOS) is tested in stage 1, while
the server work runs, so a negative result changes the plan before stage 2 starts rather than during
it.

**What it costs.** Stage 2 is the riskiest stage (most of its slices are native, concurrent or
security work). Enterprises that need SSO wait until stage 3. Windows and Linux users wait for stage 3
although the Tauri app would mostly run there already.

### ADR-5. Audio pipeline

**Decision.** Stage 1 uses baresip's own platform audio modules plus `webrtc_aec` (WebRTC audio
processing: AEC3, noise suppression, AGC) on macOS. The Rust core owns device enumeration and hot-plug
detection and tells the engine which device to use for capture, playback and ringing. On iOS (and later
Android) the OS voice processing path is used (iOS VoiceProcessingIO under the CallKit-activated audio
session; Android `VOICE_COMMUNICATION` source), and `webrtc_aec` is disabled.

Stage 1 on macOS: the core lists devices through CoreAudio on a blocking-pool thread, never on the
engine thread, and wakes on CoreAudio listeners for the device list and the default input and output.
Capture, playback and ring each keep their own choice, stored by CoreAudio device UID: the system
default or one device; ring draws from outputs. A chosen device that disappears hands its role to the
system default, and the role goes back to it when it returns. The engine receives the device name
(baresip's `coreaudio` module looks devices up by name) or `default`, writes it into the baresip
configuration for new calls and applies it to every live call: the player is restarted; the source is
restarted only while the call transmits, otherwise the name is kept for the moment audio starts. Just
before a call's audio first starts (the answer to our offer, or our answer to an incoming call), the
engine opens each chosen non-default device the call is about to use once and closes it again. A
device that cannot be opened, at that moment or when it is chosen during a live call, moves that call
to the default and is reported with `AudioDeviceFailed`; the call ends only if the default cannot be
opened either. A device change is applied even when the caller drops the reply, so the core does not
wait for the engine. The core hands routes to an `AudioRouteSink` from a runtime worker, so `route`
must return at once and never wait for the engine; one `AudioDevices` handle routes at a time, a
second `start_audio` is refused until the first handle is dropped, and the new handle sends its first
route only after the old one has finished its last. Stage 1 ships the routing logic in
the core and the device command in the engine; the adapter that connects them in the application and
carries `AudioDeviceFailed` back to the core is not part of it yet, so the mid-call unplug check is run
by hand (`crates/hail-core/tests/audio_engine_manual.rs`). Known gaps: two devices with the same name in
one direction cannot be told apart by the module, which opens the first; a device whose name is 64 bytes
or longer may not be found by the module and then falls back as above; hot-plug notifications in a
process without a running main run loop are not verified yet; Bluetooth profile switches that change a
device's streams without changing the device list are seen only on the next list change; the open
check before audio starts runs on the engine thread at 8 kHz mono, so on a Bluetooth headset it may
switch the profile once more and delay the start of the call, and a device that passes it may still
fail to open with the call's own format (not measured yet); the choices are not persisted yet.

Mute is per call and lives in the engine: `SipEngine::set_mute(call, muted)` sets baresip's mute flag
on the call's audio stream on the engine thread. The source keeps running and the call keeps sending RTP
with silent samples, so the peer sees no re-INVITE, DTMF still goes out, and hold and
resume do not touch the flag. The flag belongs to the call's audio stream: it survives hold, resume, a
re-INVITE that changes the codec and a capture device change, and it ends with the call; the next call
starts unmuted. It can be set in any phase once the call has an audio stream (an incoming call can be
muted before it is answered); a call without one yet answers `InvalidState`. Repeating the current value
changes nothing; a change is reported once as `MuteChanged`, and the snapshot carries `muted` for every
call. Like a device change, mute is applied even when the caller drops the reply. Frames the source
captured just before the flag flipped may still go out (a few packets).

**Why.** Least new native code before the first call; the modules are proven. A Rust-owned audio graph
(needed for N-way mixing, recording taps, per-call effects) can replace the modules behind the same
core API in stage 3 without UI changes.

**Rejected.** Writing a cpal-based audio graph in stage 1: more risky native/realtime code before the
first call.

### ADR-6. Client storage and secrets

**Decision.** Non-secret state (profile cache, history, contacts cache, settings) in SQLite through
`rusqlite` with the bundled build. Secrets (refresh token, device key, SIP passwords) only in the OS
store: macOS/iOS Keychain (stages 1–2); Windows Credential Manager, Linux Secret Service and Android
Keystore-wrapped storage (stage 3). Every backend implements one trait, `auth::SecretStore` (`load`,
`save`, `delete`; values are `Secret`), and lives in `hail_core::secrets`.
`open_secret_store(choice)` returns the store together with the `Backend` it picked and logs that
backend at start; callers show it (`hail-cli` in its JSON, the desktop app as a banner for
`Ephemeral` and `LoginKeychain`).

- **`Auto` (default).** macOS: only the data protection keychain (`kSecUseDataProtectionKeychain`),
  generic-password items under the service `dev.globalart.hail`, never synchronisable, with
  `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`: background token refresh and provisioning sync
  read secrets while the screen is locked, and `ThisDeviceOnly` keeps them out of backups and device
  migration. The data protection keychain only accepts a binary signed with a `keychain-access-groups`
  entitlement backed by a provisioning profile, which is the signed app built in D8; D8 also pins the
  access group in every query (`kSecAttrAccessGroup`). Linux: the default collection of the Secret
  Service on the session bus. When the store is not there (missing entitlement, which is every unsigned
  or ad-hoc signed build such as `cargo test`, `tauri dev` and `hail-cli`; no keychain; no session bus;
  no Secret Service; no default collection) `Auto` returns `Backend::Ephemeral { reason }`: secrets
  stay in memory and the user signs in after every start. `Auto` never returns the login keychain and
  never writes a file. A store that is there but answers its probe with another error (locked, denied,
  an unknown status) stays in use, and its errors reach the caller on each call.
- **`LoginKeychain` (development, macOS).** Only an explicit choice by the user:
  `hail-cli --secret-store login-keychain` or `HAIL_SECRET_STORE=login-keychain`; the desktop app reads
  the variable only in debug builds (`cfg(debug_assertions)`) and release builds ignore it. The one
  exception is the owner's preview build (Cargo feature `preview-keychain`, off by default, never
  released, refused by every signing and notarisation script; RELEASE.md section 9): it defaults to the
  login keychain and reads the variable in every profile. The choice
  is taken from the user's input only, never in answer to an error. Items go to the file-based login
  keychain under a separate service, `dev.globalart.hail.dev`, so development items never mix with
  release ones and `security delete-generic-password -s dev.globalart.hail.dev`, repeated until it finds
  nothing, removes them. macOS asks for access again after each rebuild, because the item's access list
  names the signature of the binary that created it. Elsewhere this choice gives `Ephemeral`
  (`UnsupportedPlatform`).
- **`Memory`.** An explicit choice for tests and scripts.

**Store failures.** A store in use that fails is an error: sign-in fails with that error, the refresh
token issued a moment earlier is revoked on a best-effort basis, and the session is not kept in memory
only. Errors tell apart `Unavailable(reason)`, `Locked`, `Denied`, `Status(code)` and `Failed`; their
text never carries a secret, a key or an address.

**Opaque keys.** A `SecretKey` (kind, issuer, optional subject such as the SIP account id) is stored
under the account `"{kind}.{h}"`, where `h` is the first 32 hex digits of SHA-256 over
`"hail.secret-key.v1" 0x00 issuer`, followed by `0x00 subject` when there is a subject. The keychain
`account` attribute and Secret Service attributes can be read without unlocking, so this keeps the
server address and account ids away from a casual look at the keychain; it does not hide them from
anyone who hashes a list of known server addresses. Each backend refuses an account that is not a
known kind followed by 32 lower-case hex digits before calling the OS. A test pins the format, since
changing it orphans every stored secret.

**Memory.** The backends are blocking; async callers run them through `spawn_blocking`. Bytes read
from a store go into a `Zeroizing<Vec<u8>>` and become the `Secret`'s string without a copy; bytes that
are not UTF-8 are an error and are wiped. Copies held inside Security.framework or the Secret Service
client, including the buffer a keychain lookup returns, are outside Hail's control.

**Rejected.** Falling back to the login keychain when the data protection keychain refuses: every
unsigned build, and a release build with a broken entitlement, would quietly keep long-lived tokens in
a file keychain whose access list follows the user's clicks. A plaintext or self-encrypted file on any
platform.

### ADR-7. Application layer `hail-client`

The core modules (`auth`, `provisioning`, `accounts`, `call_model`, `audio`, `diagnostics`, `history`) are state
machines without I/O; each says that an executor drives them. `hail-client` is that executor: one crate with one
actor and one request table (`Client::execute`) over the core, the SIP engine and the secret store. The Tauri
commands of the desktop app and `hail-cli` are thin wrappers over it, so both clients share one implementation of
sign-in, provisioning, calls and history. The webview gets state through an ordered channel (a full snapshot, then
parts of state with a growing `rev`) and never receives a URL, a path, a password or log text it can act on. The
contract is in `docs/design/BRIDGE.md`.

## 3. Client security

- **Server trust.** Server identity is the TLS certificate validated against the OS trust store.
  Managed deployments can pre-set the server URL and an optional SPKI pin through MDM / managed
  config. The sign-in screen always shows the server's domain: the host typed while discovery runs, then
  the host of the discovered issuer. A discovery document is accepted only from its issuer's own origin
  (SERVER §3), so the domain shown after discovery is the confirmed one; after an HTTPS redirect or a DNS
  SRV lookup it can differ from the host typed (an e-mail domain whose document lives on another host).
  Browser sign-in only opens URLs on the issuer's origin, over HTTPS or over HTTP on a loopback host; the
  URL never reaches the webview. Stage 1: the client core verifies with rustls against the roots read from
  the OS trust store (`rustls-native-certs`) on desktop, which checks neither revocation nor platform trust
  settings such as Apple's per-certificate policies; on iOS it verifies through the platform verifier
  (`rustls-platform-verifier`, SecTrust) off the runtime worker, with configured extra roots added as
  anchors and the host name still checked, and looks SRV records up through `DNSServiceQueryRecord`.
  `deny.toml` leaves `webpki-root-certs` out of the graph: the platform verifier pulls it in for wasm32
  only, and Hail builds nothing for wasm32. `AuthClient::new` reads the trust store synchronously, so it is created at
  start-up or in a blocking task, and a new client is needed to pick up roots added later. System proxies
  are not used in stage 1.
- **Dev-mode servers.** If discovery reports `dev_mode: true` (SERVER §4), every app screen shows a
  persistent "development server" banner; nothing else changes.
- **Profile trust.** A profile is accepted only from the signed-in server over TLS. It can configure
  SIP, media, policy and branding values from a fixed schema; it cannot run code, open arbitrary URLs
  in embedded views, or add trust anchors outside a named SIP server (a custom CA in a profile is
  scoped to that SIP server's hostnames).
- **Signalling and media.** TLS for SIP by default with certificate verification. SDES-SRTP keys are
  only offered over TLS; SDES over UDP/TCP is refused unless policy explicitly allows it (and the UI
  then shows the call as unencrypted). DTLS-SRTP preferred when the far end supports it (stage 3).
- **SIP TLS trust.** With `TlsTrust::SystemRoots` the desktop engine loads the OS roots
  (`rustls-native-certs`) into libre's OpenSSL store. On iOS the engine instead sets a certificate
  verification callback on libre's SIP TLS context: it builds a `SecTrust` from the chain the server sent,
  with the SSL policy for the name libre verifies (the host or IP address given to `tls_set_verify_server`),
  and accepts only when `SecTrustEvaluateWithError` succeeds, so roots installed by a profile or MDM and
  Apple's distrust decisions apply. A missing name, an unreadable chain or any Security framework error
  refuses the handshake. libre creates its SIP TLS context only when it binds the first local address, so the iOS engine also starts when no address is usable (airplane mode, a tunnel at cold start): it sets the callback on the context as soon as one exists, at start and again after every transport rebuild on a network change, and until then the empty trust store refuses every TLS handshake. CA files and `AllowInsecureTls` work as on desktop. The evaluation runs
  synchronously on the engine thread, which also drives SIP timers and media, so it may not use the
  network (`SecTrustSetNetworkFetchAllowed(false)`): a slow or hostile network cannot stall a call during
  a TLS reconnect. Apple does not fetch a missing intermediate, so the server has to send its full chain,
  as OpenSSL on desktop already requires.
- **Untrusted input.** SIP messages, SDP, discovery documents, profiles, URI-handler arguments and
  push payloads are untrusted. Rust parsers are fuzzed with `cargo fuzz`; the libre SIP/SDP parsers get
  a libFuzzer harness in CI (ROADMAP T4). URI-handler invocations never dial silently; they pre-fill
  the dialer and require one click.
- **Logs.** A redaction layer removes `Authorization`, `Proxy-Authorization`, SDES `a=crypto` keys,
  tokens and passwords before anything reaches a file or an export bundle. Redaction repeats until
  the text stops changing; text that does not settle within a fixed number of passes is replaced
  whole rather than written half-redacted. A log longer than the export limit is cut where no
  detected secret spans the cut. Dropping the export future before the write finishes removes the
  file; a crash mid-write may leave a truncated `.tar` whose content is already redacted. Known
  gaps: a `Negotiate` token in a Debug-printed header struct, XML-escaped elements such as
  `&lt;password&gt;`, a secret element whose value sits in a nested child element, the second
  field of a two-field `Basic(user, password)` tuple, a name right after an escaped control
  character other than a line break or tab (such as `\f` or `\0`), and URL userinfo longer than
  1 KiB are not hidden. SIP traces are off by default and auto-expire after 24 hours.
- **Updates.** macOS: Tauri updater with Ed25519-signed manifests, plus Apple notarisation; Windows
  Authenticode, signed deb/rpm repositories and Flatpak in stage 3. Releases carry SBOMs and Sigstore
  provenance. Server policy can pin a version range, pause auto-update, or point at a mirror.
- **Revocation.** On sign-out, device or session revocation (event channel) or a 401 on profile fetch
  whose token refresh the server refuses with `invalid_grant`, the client unregisters provisioned
  accounts, deletes their secrets from the OS store, drops the profile cache and deletes the local call history of
  those accounts. A 401 that a successful
  refresh does not cure counts as the server being unavailable. Manual accounts are untouched.

## 4. Sign-in and accounts in the client

**Sign-in flows.** The discovery document lists methods, each with a `flow`. The client implements
flows; method `type` is only a label and icon hint. From stage 1 the client implements:
- `challenge`: a server-driven step loop on `/oauth/challenge`; each step describes its input fields
  (`text`, `secret`, `otp`, `choice`) and the client renders them generically. Password works this way
  in stage 1; LDAP bind and TOTP become new server methods and steps with no client change.
- `browser`: system browser with PKCE and a loopback redirect (macOS) or `ASWebAuthenticationSession`
  (iOS). In stage 1 it is exercised by the server's own hosted password page, which the admin console
  needs anyway, so OIDC and SAML-via-broker in stage 3 need no client change.
- Unknown flows are listed greyed out with "requires a newer version of the app".

Two later flows do need a client update, by nature: `negotiate` (Kerberos, needs OS GSSAPI/SSPI calls)
and `device` (device-code display), both stage 3.

**Accounts.**
- Two kinds: **provisioned** (from the server profile, read-only for the user except personal
  preferences such as ring device) and **manual** (entered by the user).
- The app works without any server (manual-only mode) for users of plain SIP providers.
- When signed in, server policy `manual_accounts` decides: `allow` (default), `deny` (existing manual
  accounts are disabled and hidden while signed in; re-enabled after sign-out), `allow_domains`
  (only listed SIP domains), or `view_only` (existing manual accounts stay listed and keep registering
  and calling; the user cannot add or edit one but may remove one). Provisioned accounts are not
  affected by any value.
- One Hail server per client in stages 1–3. Multiple servers in stage 4.

## 5. Network behaviour

- **Transport.** Profile chooses; default TLS over TCP. TCP/TLS flows send CRLF keep-alives (RFC 5626
  §4.4.1) every 30 s; UDP uses `rport` and 25 s keep-alives. SIP Outbound (instance-id, reg-id) is
  used when the registrar advertises `outbound`.
- **NAT.** Stage 1: STUN for SDP addresses. Stage 2: TURN with credentials issued by the server (TURN
  REST shared-secret scheme, coturn compatible), used even without ICE: the client advertises its relay
  address, which works against PBXs that do not do ICE. Stage 3: full ICE. Without TURN or ICE, Hail
  relies on symmetric RTP; the interop guide documents the PBX settings this needs (e.g. Asterisk
  `rtp_symmetric`, `force_rport`, `rewrite_contact`, which are not all on by default).
- **Network change (stage 2, also used on macOS).** The core subscribes to OS path changes
  (NWPathMonitor on Apple platforms; ConnectivityManager, IP interface notifications and netlink with
  their platforms in stage 3). On change: close flows, open a new flow, re-REGISTER, then re-INVITE each
  active call with the new address (ICE restart when ICE is in use). Target: audio back within 2 s on a
  Wi-Fi ↔ LTE switch. SIP has no MOBIKE equivalent; the re-INVITE is the mechanism.
- **QoS.** DSCP EF for audio, AF41 for video, CS3 for SIP. Windows ignores DSCP without a QoS GPO; the
  admin guide says so.
- **Battery (mobile).** No SIP socket while idle in background. Mobile devices register through the
  Hail edge, which holds the upstream registration and wakes the device with a push (SERVER S-ADR-5).
  Android (stage 3) has an opt-in "always connected" mode with a foreground service for devices without
  Google services.
- **Server outage.** HTTP calls to the Hail server back off exponentially (1 s to 5 min, jittered).
  SIP registrations continue independently (principle 1).

## 6. UX: screens and scenarios

Original visual design; mock-ups follow in a separate step, macOS first, then iOS.

Screens:
1. **First run**: server address or work e-mail; "use without a server" link (manual SIP account).
2. **Sign-in method picker**: methods from the server's discovery document, in its order; one usable
   method means skip straight to it. A `challenge` method signs in through the browser (the hosted
   page and the loopback redirect) whenever the system can open one.
3. **Challenge step**: the in-app form, with fields described by the server (username and password in
   stage 1; one-time code later). It is the fallback for a `challenge` method on a platform with no
   browser opener.
4. **Browser sign-in waiting**: "continue in your browser", cancel. Back and cancel return to the
   address screen when the method started by itself, and to the picker otherwise.
5. **Main window**: dialer, history, contacts/directory, voicemail badge, account status strip.
6. **Incoming call**: always-on-top window on macOS (several stacked when calls overlap), CallKit UI on
   iOS. Shows caller, account it came to, answer / decline / answer-and-hold.
7. **Active call**: line cards for every call; hold, mute, keypad, transfer, add call, merge (stage 3),
   record (stage 3), devices, quality indicator.
8. **Transfer flow**: one control with two paths: "transfer now" (blind) and "talk first" (attended,
   then complete or cancel).
9. **Conference panel** (stage 3): participants, per-leg mute / drop, split back to lines.
10. **Settings**: accounts (provisioned with lock icon and source, manual editable; under `view_only` the add
    button is disabled with a reason and manual accounts are read-only with remove still available), audio
    devices with mic level meter, test tone, separate ring device; hotkeys (stage 3); network; language;
    about/update.
11. **Call diagnostics**: live codec, packet loss, jitter, RTT, estimated MOS, media path (direct /
    TURN), signalling and media encryption state; "export diagnostics" button.
12. **Device health** (iOS, stage 2): push registered yes/no, relay reachable, last push test, edge
    registration state; "calls arrive only while the app is open" when push is unavailable.
13. **State screens**: signed out by admin, update required, server unreachable (cached profile in use),
    development-server banner.

Key scenarios to design and test end to end: first run to first call in under a minute; second call
arriving during a call; attended transfer with the consult leg on another account; Wi-Fi drop mid-call;
headset unplugged mid-call (audio moves to the default device without dropping the call); admin revokes
device during a call (call continues, no new registrations); iPhone locked and app closed, call
arrives (stage 2).

### Dial links (`tel:`, `sip:`, `sips:`, `callto:`)

**Registration (macOS).** `apps/desktop/src-tauri/Info.plist` declares the four schemes in
`CFBundleURLTypes`; Tauri merges it into the bundle. macOS delivers a link as `RunEvent::Opened`,
both when it launches the app and when the app already runs. A second copy started with links in its
arguments hands them to the first through the single-instance plugin; only arguments with one of the
four schemes are read. Every link goes through `hail_core::uri::parse`; the link text is never logged,
only the error kind.

**Parser rules.** At most 512 bytes of printable ASCII: control characters, spaces, NUL and any
non-ASCII byte are refused, so Unicode hosts are rejected rather than IDNA-normalised (punycode
`xn--` labels are plain ASCII and pass). Percent escapes of control or non-ASCII bytes are refused.
- `tel:` global (`+` and digits) or local (digits, `*`, `#`) numbers, at most 32 symbols. Visual
  separators `-` `.` `(` `)` and `%20` are dropped; `%23` is `#`. A local number without
  `phone-context` is accepted, since browsers produce such links. `ext`, `isub` and `phone-context`
  are validated and dropped; any other parameter is refused. The extension is not dialled.
- `sip:` and `sips:` `[user@]host[:port]`. Any `?` (headers such as `Replaces`, `Route`, `body`,
  `Call-Info`, `subject`) is refused, as is a password in the user part. The host is a DNS name of at
  most 253 characters, IPv4, or a bracketed IPv6 literal without a zone; the last label of a DNS name
  starts with a letter, so `0x7f.0.0.1` or `example.123` never reach a resolver that reads them as
  IPv4. The port is 1–65535. `transport` (`udp`, `tcp`, `tls`; not `udp` on `sips:`) is validated
  and dropped: the account profile chooses the transport (§5), so a link cannot ask for plain UDP and
  the dialler ignores any transport a target might carry. `user` (`phone`, `ip`) is kept. Any other
  parameter (`maddr`, `lr`, `method`, …) is refused, and a repeated parameter is refused.
- `callto:` is a number as in `tel:`, or a nested `sip:`/`sips:` URI.

The result is canonical: lower-case scheme and host, upper-case escapes, decimal port, parameters in
a fixed order. Parsing the canonical form gives the same result. Normalising can lengthen a link (an
IPv4-mapped IPv6 host prints in dotted form), so a link whose canonical form exceeds 512 bytes is
refused as well.

**Bridge contract.** The shell keeps one pending link; a newer link replaces it, so quick repeated
links never pile up. On each accepted link the shell shows the main window and emits
`hail://dialer-prefill` to it with `{ "kind": "number" | "sip", "target": string, "display": string }`
(`target` is the dial string or the canonical SIP URI; `display` is safe to show as is). The command
`dialer_take_prefill` (main window only) returns the pending link or `null` and clears it; the event
is only a hint. The UI calls the command at start (a link that launched the app arrives before the UI
listens) and after each event, but only once the dialer can be shown: after sign-in or in
manual-only mode. Until then the link stays pending and the UI may show the sign-in screen. The UI
fills the dialer with `target`, shows `display` and starts the call only on the user's click; a link
never starts a call by itself. A rejected link changes nothing and emits nothing.

## 7. Owner decisions and open questions

### Accepted on 2026-12-02

| # | Question | Decision | Where it is reflected |
|---|---|---|---|
| 1 | Who is it for | Open-source product; every user deploys their own server. Not a hosted service, no special deployment for any company | One organisation per installation, `org_id` kept (SERVER S-ADR-7) |
| 2 | Platforms and order | Server first; macOS, then iOS; Windows, Linux, Android after | ADR-4; ROADMAP stages 1–4 |
| 3 | Sign-in methods at start | Username and password only; OIDC and the rest later; `admin/admin` only in explicit dev mode | SERVER §4 (dev mode), §4 method scope; client flow contract §4 above |
| 4 | Licence | MIT for everything | ADR-2 |
| 5 | Publishing and push | The owner publishes the apps from his own Apple and Google developer accounts; one store app serves all self-hosted servers; the owner runs and pays for the push relay, which alone holds the APNs and FCM keys | SERVER S-ADR-5; ROADMAP §5 (App Review) |

### Still open

1. **Who may use the public push relay?** Default: any self-hosted server registers automatically,
   with per-server quotas; the owner can block a server. Alternative: registration needs manual
   approval, which stops anonymous abuse but adds a support queue for the owner.
2. **OIDC timing.** Default: stage 3, as decided. During stage 2 the server lane is mostly idle (stage 2
   is iOS, edge and relay), so OIDC could be built in parallel and ship with stage 2 at no schedule
   cost. Say if that is wanted.
3. **Legal identity of the publisher.** The apps and the relay are published personally, so the
   owner's name appears as seller and he is the data controller for relay data (device push tokens,
   server registrations) under the privacy policy. Default: publish personally with a minimal-data
   privacy policy (ROADMAP P1). Alternative: a legal entity before the first store submission.

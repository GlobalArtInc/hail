# X1 spike: baresip on iOS with CallKit

Status: **partial, no verdict.** Written 2026-12-06. ROADMAP X1 asks for a go / no-go backed by
measurements on a real iPhone. None exist yet, so this document records what was built, what was
checked on a Mac (first without Xcode, then the iOS build with Xcode but no device), and exactly what
a person with an iPhone has to measure.

## 1. What is in the repository

| Piece | Where | What it does |
|---|---|---|
| iOS targets for the engine crate | `crates/hail-sip-sys/build.rs` | `aarch64-apple-ios` and `aarch64-apple-ios-sim` build libre, baresip, opus, libg722 and the vendored OpenSSL with the stage 1 module set plus `audiounit`. CMake gets `CMAKE_SYSTEM_NAME=iOS` (from the `cmake` crate), `CMAKE_OSX_SYSROOT=iphoneos` or `iphonesimulator` from the target ABI, `CMAKE_OSX_ARCHITECTURES=arm64`, `CMAKE_MACOSX_BUNDLE=OFF` and `CMAKE_OSX_DEPLOYMENT_TARGET` from `IPHONEOS_DEPLOYMENT_TARGET` (rustc default when unset). Other iOS architectures fail the build. |
| xcframework build | `scripts/ios-xcframework.sh` | Builds both targets with `cargo build -p hail-sip-sys --release --locked`, takes the static libraries from Cargo's build-script messages, merges them per target with `libtool`, adds the libre headers and `baresip.h`, and runs `xcodebuild -create-xcframework`. Output: `spikes/ios-callkit/Frameworks/HailBaresip.xcframework`, ignored by git. |
| Script test | `scripts/ios-xcframework-test.sh` | Runs the script against a stub toolchain in a throwaway git repository: both slices are built; a missing SDK, a missing slice, a library that is not arm64 only, a slice with the wrong Mach-O platform and each missing required symbol fail and write nothing; an output directory git does not ignore is refused before anything is built. |
| Call flow | `spikes/ios-callkit/CallFlow` | Pure Swift package with `CallCoordinator`: the one place that decides when the engine may dial or answer. Tested with `swift test`. |
| Engine bridge | `spikes/ios-callkit/Sources/HailSpikeEngineC`, `.../HailSpikeEngine` | A small C facade over baresip (`hail_spike_start`, `dial`, `answer`, `hangup`, `hold`, `stop`) and a Swift class `BaresipEngine` that implements the coordinator's `CallEngine`. |
| CallKit provider | `spikes/ios-callkit/Sources/HailCallKitSpike` | `SpikeCallProvider`: a `CXProvider` delegate plus explicit calls `reportIncomingCall(from:)`, `startOutgoingCall(to:)`, `endCall`, `setHeld`, `shutdown`. |

The spike is a Swift package, not an app: SwiftPM cannot produce a signed iOS app bundle. Section 4
describes the app shell a tester creates in Xcode around it. Nothing here is part of the Cargo
workspace or of the shipped product; UniFFI bindings of the Rust core and the real iOS app are
stage 2 (I1, I2, I4).

### Audio rule

`audiounit` on iOS opens the VoiceProcessingIO unit when a call's media starts, that is when baresip
sends or receives an answer with SDP. CallKit owns the audio session and activates it later than the
call itself. The coordinator therefore never calls `dial` or `answer` before
`provider(_:didActivate:)`:

- outgoing: `CXStartCallAction` is fulfilled at once (after setting the `.playAndRecord` / `.voiceChat`
  category, without activating the session); `dial` runs on `didActivate`;
- incoming: `answer` runs only when all three have happened, in any order: the user answered in
  CallKit, the session is active, and the INVITE has arrived;
- after `didDeactivate` the next call waits for a new activation.

Registration (`register`, which starts the engine thread) is allowed before activation: it opens no
audio.

### Engine facade

- One engine per process, one call at a time (`call_max_calls 1`); baresip rejects a second INVITE
  with 486.
- libre runs on its own thread (`re_main`); commands go through an `mqueue`, events come back from
  that thread and the Swift side moves them to the main queue in order.
- The SIP password is copied once, handed to `account_set_auth_pass`, then overwritten and freed; it
  is not part of the AOR string, so baresip does not print it.
- `stop` is forced (`ua_stop_all(true)`): no un-REGISTER is sent.
- Configuration: `sip_listen 0.0.0.0:0`, UDP, TCP and TLS, `sip_verify_server yes`, `audiounit` for
  player, alert and source.

## 2. What was checked, and on what

The first checks ran on a Mac with only the Command Line Tools (no Xcode, so no iOS SDK and no
`xcodebuild`) and no iPhone. The iOS build was run on 2026-12-12 on a Mac mini (arm64, macOS 27.0)
with Xcode 27.2 selected through `DEVELOPER_DIR` and the iPhoneOS and iPhoneSimulator 27.2 SDKs, no
simulator runtime and no iPhone, with `IPHONEOS_DEPLOYMENT_TARGET=15.0`.

| Check | Result |
|---|---|
| `cargo build -p hail-sip-sys --release --locked --target aarch64-apple-ios`, empty target directory | Passes in 2 min 19 s, OpenSSL included, on a machine busy with other builds. The first run failed in baresip's CMake configuration: on iOS CMake makes every executable a `MACOSX_BUNDLE`, and baresip's `install(TARGETS baresip_exe ...)` has no `BUNDLE DESTINATION`. `build.rs` now sets `CMAKE_MACOSX_BUNDLE=OFF` for iOS; only the `baresip` library target is built, so no executable or bundle is produced either way. |
| The same for `aarch64-apple-ios-sim` | Passes in 3 min 3 s. `openssl-src` configures OpenSSL as `iossimulator-xcrun`, which has no assembler code; the device build (`ios64-cross`) has it. |
| opus `ERRORRuntime cpu capability detection needed for MAY_HAVE_NEON` | Not an error: opus calls `message(ERROR ...)`, which CMake prints as a plain notice, and configuration goes on. On iOS opus sets `OPUS_PRESUME_NEON`, so the library is built with `OPUS_ARM_PRESUME_NEON_INTR` and without run-time detection: `nm` shows the generic objects (`bands.c.o`, `celt_lpc.c.o`, `NSQ.c.o`, ...) calling the `*_neon` functions directly. |
| `scripts/ios-xcframework.sh` | Exit 0 (14 s with both targets already built). Slices: `ios-arm64/libHailBaresip.a` 12 370 744 bytes, `ios-arm64-simulator/libHailBaresip.a` 11 501 952 bytes. |
| Slice contents | `lipo -info`: arm64 only in both. `otool -l`: all 1555 members of the device slice have `LC_BUILD_VERSION` platform 2 (iOS), all 1532 members of the simulator slice platform 7 (iOS simulator), minimum OS 15.0 everywhere. `nm -gU` finds every symbol the script requires. |
| Throwaway link of the whole archive (`-force_load`) into a C `main` that calls `baresip_init`, per slice | Links with no undefined symbols and no warnings against CoreFoundation, CoreAudio, AudioToolbox and libresolv only; the binaries carry platform IOS and IOSSIMULATOR. Nothing was run. |
| `scripts/ios-xcframework-test.sh` | Passes. |
| `swift test` in `spikes/ios-callkit/CallFlow` | 15 tests pass. |
| Mac Catalyst stand-in (`-target arm64-apple-ios15.0-macabi`, macOS SDK with iOS support, where `TARGET_OS_IPHONE` is 1) | `engine.c` and baresip's `audiounit` sources compile without warnings (`-Wall -Wextra`); the three Swift modules type-check in Swift 6 mode against CallKit and AVFAudio. Nothing was linked. This only shows that the code is consistent with the APIs; it says nothing about iOS behaviour. Run by hand; no script in the repository repeats it. |
| C facade on macOS (linked against the macOS `hail-sip-sys` libraries, AddressSanitizer and UBSan, throwaway program) | Start, a second start (`EALREADY`), a command without a call (reported as `COMMAND_FAILED`), stop, a command after stop (`ENOTCONN`) and a restart all behave; no sanitizer report; the password does not appear in the output. No call was made. The program was throwaway; no script in the repository repeats this run. |
| `cargo test -p hail-sip-sys` on macOS and in the Linux builder container | Pass; the Linux and macOS module sets are unchanged. |

## 3. How to reproduce

On a Mac with Xcode and the iOS platform installed (`xcodebuild -downloadPlatform iOS`):

```
sudo xcode-select -s /Applications/Xcode.app
scripts/ios-xcframework.sh
cd spikes/ios-callkit
xcodebuild build -scheme HailCallKitSpike -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO
```

`IPHONEOS_DEPLOYMENT_TARGET` defaults to 15.0 in the script. The script fails, and writes nothing,
when Xcode, either SDK or any expected library is missing, when the merged library is not arm64 for
the right Mach-O platform (iOS 2, simulator 7), when one of `baresip_init`, `mod_table`,
`exports_audiounit`, `re_main`, `SSL_CTX_new`, `opus_encoder_create`, `g722_encoder_new` is not
defined, when the xcframework does not contain exactly the `ios-arm64` and `ios-arm64-simulator`
slices, or when the output directory is not ignored by git.

Tests that need no Xcode (neither runs in CI yet):

```
scripts/ios-xcframework-test.sh
cd spikes/ios-callkit/CallFlow && swift test
```

With the Command Line Tools only, `swift test` needs
`-Xswiftc -plugin-path -Xswiftc /Library/Developer/CommandLineTools/usr/lib/swift/host/plugins/testing`
to find the Swift Testing macros.

## 4. Test app for the device (not in the repository)

1. In Xcode create an iOS App project, add `spikes/ios-callkit` as a local package and link
   `HailCallKitSpike`.
2. Info.plist: `NSMicrophoneUsageDescription`; `UIBackgroundModes` with `audio` and `voip`. Sign with
   the owner's team.
3. Create one `SpikeCallProvider(account:)` at launch. The AOR is a baresip account line without the
   password, for example `<sip:1001@lab.host:5061;transport=tls>`; the password goes into
   `authPassword`, the lab CA (`interop/certs`) into `caPEM`.
4. Buttons: "Report incoming" (`reportIncomingCall(from:)`), "Call" (`startOutgoingCall(to:)`),
   "Hang up", "Hold"; a text view showing `coordinator.timeline` and `coordinator.lastFailure`.
   Logs go to the unified log, subsystem `dev.globalart.hail.spike`.
5. The interop lab publishes its ports on `127.0.0.1` only. For the phone it has to be reachable on
   the LAN (or through a tunnel), with RTP ports 20000-20099 open; this change to the lab is not part
   of the spike.

## 5. What is missing for a verdict

Measurements on a real iPhone, filled into section 6:

1. **Report to registered and ringing**, target ≤ 3 s. t0 is the call to
   `reportIncomingCall(from:)` with the engine stopped. "Registered" is the first REGISTER 200;
   "ringing" is the INVITE from the lab reaching the coordinator. The lab has to call the extension as
   soon as it registers (for example an Asterisk originate fired by the tester, noted in the table).
   `timeline.reportToRegisteredAndRinging` gives the number.
2. **Two-way audio** on an outgoing call to `9196` (echo) and on an incoming call answered from
   CallKit, over TLS with SRTP.
3. **Lock screen**: incoming call while locked, answered from the lock screen, audio both ways.
4. **Hold and resume** from the CallKit UI: re-INVITE seen by Asterisk, audio back after resume.
5. **Interruption by a cellular call**: CallKit holds the SIP call, the session is deactivated and
   activated again; audio must come back.

Risks found while reading the code, to watch during the measurements:

- **Interruptions**: baresip's `audiounit` module has an interruption hook (`audiosess_interrupt`) but
  nothing calls it on iOS; after a cellular call the VoiceProcessingIO unit may stay stopped. If item
  5 fails, the fix is to restart the audio units on `didActivate` (stage 2, I4).
- **TLS trust**: libre uses OpenSSL, which does not see the iOS trust store. The spike accepts a CA in
  PEM; production needs a decision (bundled roots or verification through `SecTrust`).
- **IPv6**: `sip_listen 0.0.0.0:0` listens on IPv4 only; App Review tests on IPv6-only NAT64 networks.
- **DNS**: on iOS libre takes name servers from `res_ninit` (its SystemConfiguration path is compiled
  out for `TARGET_OS_IPHONE`). Not tried on a device.
- **Background**: without push (stage 2) the sockets are suspended when the app leaves the foreground
  without an active call; the measurement in item 1 is taken with the app in the foreground.
- **Headers as a module**: the xcframework carries the libre headers and `baresip.h` flat, without a
  `module.modulemap`, and `HailSpikeEngineC` includes `<re.h>`. How SwiftPM exposes the headers of a
  static xcframework to a C target built with modules on is not verified: `xcodebuild build` has not
  run. If it fails, add a `module.modulemap` to the slice headers or build the C target with
  `-fno-modules`.
- **Outgoing call order**: `reportOutgoingCall(with:startedConnectingAt:)` is sent after
  `didActivate` and `dial`, while Apple's Speakerbox sample sends it right after fulfilling
  `CXStartCallAction`. If CallKit on the device waits for that report before activating the session,
  the call never starts: `dial` waits for `didActivate`. Check on the device that `didActivate`
  arrives for an outgoing call before the report; if it does not, report started connecting right
  after fulfilling the action.
- **Engine start on the main thread**: `BaresipEngine.register` runs on the main actor, and
  `hail_spike_start` blocks its caller until the engine thread has loaded the modules, created the
  TLS context and allocated the user agent. That time is inside the 3 s of item 1 and freezes the UI
  while it lasts. Accepted for the spike; stage 2 starts the engine off the main thread.
- **Linking**: the package links AudioToolbox, CoreAudio, CoreFoundation and libresolv for the
  engine. A throwaway link of the whole xcframework archive with exactly these succeeded for both
  slices (section 2); the Xcode build of the package itself has not run.

## 6. Measurements (to be filled in on a device)

Device and environment:

| Field | Value |
|---|---|
| iPhone model |  |
| iOS version |  |
| Xcode version |  |
| Commit |  |
| Network (Wi-Fi / LTE, IPv4 / IPv6) |  |
| Lab PBX and transport |  |

Report to registered and ringing (repeat at least 10 times; target ≤ 3 s):

| Run | report → registered (s) | report → INVITE (s) | `reportToRegisteredAndRinging` (s) | Notes |
|---|---|---|---|---|
| 1 |  |  |  |  |
| 2 |  |  |  |  |
| 3 |  |  |  |  |
| 4 |  |  |  |  |
| 5 |  |  |  |  |
| 6 |  |  |  |  |
| 7 |  |  |  |  |
| 8 |  |  |  |  |
| 9 |  |  |  |  |
| 10 |  |  |  |  |
| median / max |  |  |  |  |

Call scenarios:

| Scenario | Pass / fail | Audio out | Audio in | Notes (logs, SIP trace) |
|---|---|---|---|---|
| Outgoing to 9196 (echo), TLS + SRTP |  |  |  |  |
| Incoming, answered in the app |  |  |  |  |
| Incoming while locked, answered on the lock screen |  |  |  |  |
| Hold and resume from CallKit |  |  |  |  |
| Cellular call during a SIP call, then back |  |  |  |  |
| Remote hangup ends the CallKit call |  |  |  |  |

Problems found:

| # | Problem | Severity | Proposed fix |
|---|---|---|---|
| 1 |  |  |  |

## 7. Verdict

Not given. It needs section 6 filled in. Per ROADMAP X1, a no-go goes to the architect before
stage 2 starts.

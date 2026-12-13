# HailCore

Swift package that wraps the Rust core (`crates/hail-ffi`) for the iPhone app. It holds the
`HailCoreFFI.xcframework` binary target, the generated UniFFI bindings and host tests that start the real
core on macOS.

## Build order

The xcframework and `Sources/HailCoreFFI/hail_ffi.swift` are build outputs and are not in git. A clean
checkout has no `Sources/HailCoreFFI` directory, so `swift` and `xcodebuild` fail on the package until
`scripts/ios-core.sh` has run. Run it first, from the repository root, then use the `HailCore` scheme:

```
scripts/ios-core.sh
(cd apps/ios/Packages/HailCore && swift test)
(cd apps/ios/Packages/HailCore && xcodebuild build -scheme HailCore -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO)
(cd apps/ios/Packages/HailCore && xcodebuild build -scheme HailCore -destination 'generic/platform=iOS' CODE_SIGNING_ALLOWED=NO)
```

Run the script again after any change to `crates/**`: the bindings check the library's API checksums on the
first call, and stale bindings stop the process.

The library product is `HailCoreFFI`.

The xcframework has three slices, all arm64: `ios-arm64`, `ios-arm64-simulator` and `macos-arm64`. An app that
links it excludes x86_64 for the simulator.

## SCDynamicStore on iOS

`SCDynamicStore*` has no public header on iOS. The script runs `nm -u` on the static library of each iOS slice
and on the linked iOS probes, and fails when any undefined symbol contains `SCDynamicStore`; there is no
override. On iOS `hail-core` looks up SRV records through dnssd (`DNSServiceQueryRecord`) and does not build
`hickory-resolver`, which reads the resolver configuration through `SCDynamicStore` on Apple platforms.

## API notes

- One core runs per process. A second `startCore` fails with `refused`. If a core did not stop within its
  timeout, `shutdown` fails with `failed` and every later `startCore` in that process fails with `failed`.
- `startCore(settings:log:browser:)` takes an optional `BrowserLauncher`. Without one the core reports no browser
  and password methods use the in-app form. With one, a browser sign-in calls `launch(url:callbackScheme:)` on a
  core thread; it returns whether the web sheet started. The app passes the sheet's callback URL to
  `browserCallback(url:)`, reports any other sheet error with `browserFailed()` (both are `refused` when no
  browser step waits for them or after the first result), and sends `signin_cancel` when the user cancels the
  sheet. A password method whose sheet does not start or fails falls back to the in-app form. When the core
  stops waiting for a sheet it calls `close(url:)` with the URL it opened, from any thread; the call must not
  block, and it closes the sheet only while that URL still shows.
- `subscribe` replaces the previous listener. A listener hears `onClosed` once when its stream ends: after
  `shutdown`, when it is replaced, when it falls too far behind, or when the core fails. Subscribe again to
  get a fresh snapshot.

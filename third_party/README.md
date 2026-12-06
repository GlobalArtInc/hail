# Vendored third-party code

Native code that Hail links into its client core. `crates/hail-sip-sys` builds it from these
directories with CMake and `cc` into static libraries inside Cargo's `OUT_DIR`; nothing is built in
place and nothing is downloaded at build time except Rust crates from crates.io.

`sources.tsv` is the single source of truth for versions, upstream revisions, archive hashes and
licences. `vendor.sh` and `scripts/gen-third-party-notices.sh` both read it.

## Components

| Directory | Version | Upstream revision | Licence | Used for |
|---|---|---|---|---|
| `re` | libre v4.13.0 | `b827bcaf55a18be141ca7bcee1e22872a3a29656` (baresip/re) | BSD-3-Clause | SIP, SDP, RTP, SRTP, STUN/TURN/ICE, TLS glue, main loop |
| `baresip` | v4.13.0 | `8a4f18c1c1b5331daa026236dcdd108deff601e8` (baresip/baresip) | BSD-3-Clause | User agent core and modules |
| `opus` | 1.6.1 | release tarball, tag `v1.6.1` = `22244de5a79bd1d6d623c32e72bf1954b56235be` (xiph/opus) | BSD-3-Clause | Opus codec for the `opus` module |
| `libg722` | v1.2.8 | `4c2e79c5cbcb5ee12a97a16002a073ac83396480` (sippy/libg722) | BSD-2-Clause, CMU permissive notice, public-domain dedication | G.722 codec for the `libg722` module |
| `openssl` | OpenSSL 3.5.5 (LTS) | crate `openssl-src` 300.5.5+3.5.5 | Apache-2.0 | TLS, DTLS and AES for libre; only the licence text lives here |

libre and baresip are the latest stable releases as of 2026-12-02 (both tagged 2026-11-04).

### What was removed from the upstream archives

`vendor.sh` applies these rules and nothing else:

- `re`, `baresip`: editor and CI dot-files (`.clangd`, `.github`, `.gitignore`). The `test` and
  `webrtc` directories stay because the upstream `CMakeLists.txt` adds them unconditionally.
- `opus`: every `dnn/*_data.c` file (22 MB). These are the neural-network weight tables, compiled
  only with `OPUS_DRED` or `OPUS_OSCE`, which the build switches off explicitly, plus
  `dnn/dump_data.c`, a training utility that no build configuration compiles.
- `libg722`: everything except `LICENSE`, `README.md`, `g722*.h`, `g722_encode.c`, `g722_decode.c`
  (Python bindings, packaging, test vectors).

The upstream test suites keep their fixtures, including throwaway private keys and certificates
(`re/test/data/*.pem`, `baresip/test/mock/cert.c`). They are public test data, never compiled into
Hail; secret scanners that flag them can allow-list these paths.

### Embedded code with its own notice

`embedded.tsv` lists files inside the vendored trees whose notice differs from the component's
`LICENSE`, found by searching re and baresip for licence and copyright headers:
`re/src/crc32/crc32.c` (Gary S. Brown, "without restriction", linked),
`baresip/modules/ctrl_tcp/netstring/netstring.{c,h}` (public domain, not linked) and
`baresip/tools/fritzbox2baresip` (BSD-3-Clause, Robert Scheck, a script, not linked). The notices
generator copies their headers into `THIRD_PARTY_NOTICES.md`. All other headers only name further
copyright holders under the component's BSD-3-Clause licence.

## Module set

Stage 1 (DESIGN ADR-1), registered statically through baresip's generated `mod_table`:

- all targets: `opus`, `libg722`, `g711`, `auconv`, `auresamp`, `aufile`, `srtp`, `stun`, `turn`, `mwi`,
  `uuid`;
- macOS: `coreaudio`;
- iOS (`aarch64-apple-ios`, `aarch64-apple-ios-sim`; spike X1, `docs/spikes/X1-ios-callkit.md`):
  `audiounit`;
- Linux (headless CI only): no audio driver.

`auconv` and `auresamp` convert sample format, rate and channel count between the codec and the
audio device; without them baresip drops frames whenever the two differ. Both depend only on libre.
`aufile` reads the transmitted audio from a WAV file and writes the received audio to another; the
engine uses it when it is configured with file audio (tests and headless runs without an audio
device). It depends only on libre and is covered by the baresip notice.
`uuid` reads the SIP instance identifier (RFC 5626 `+sip.instance`) from `<conf path>/uuid`. The engine
loads it only when it is configured with an instance UUID, after writing that file into its own data
directory and pointing baresip's configuration path there; without a configured path the module would
create `~/.baresip/uuid`, so `engine_probe()` does not load it.

The build fails if baresip's generated module table differs from the requested set, if libre or
baresip was configured without `USE_OPENSSL:BOOL=ON`, or if `libre.a` does not reference
`SSL_CTX_new` (checked with `nm`, or `$NM`; when no `nm` is found the build prints a warning and
skips this one check). `cargo test -p hail-sip-sys` asserts the set the running engine reports.

`engine_probe()` is a start-up check, not an offline one: `baresip_init` opens the DNS client's UDP
socket and enumerates network interfaces, and `coreaudio` enumerates audio devices when it loads. It
sends no packets and opens no audio stream.

Excluded or deferred:

- `g722` (baresip's spandsp-based G.722): spandsp is LGPL-2.1, which the no-GPL-linking rule
  forbids. `libg722` provides the same codec under permissive terms.
- `webrtc_aec`: needs webrtc-audio-processing 1.x (BSD-3-Clause), a C++ project built with Meson
  that in turn needs abseil-cpp. Deferred; see "Open items".
- `ice`: stage 3 (DESIGN ADR-1); `stun` and `turn` do not depend on it.
- `plc`: depends on spandsp (LGPL-2.1).
- `gzrtp` (GNU ZRTP, GPL), G.729 (bcg729, GPL-3.0): not linkable, see DESIGN ADR-1.

## Where each dependency comes from

| Dependency | Source | Pinned by |
|---|---|---|
| libre, baresip, opus, libg722 | this directory | `sources.tsv` (SHA-256 of the upstream archive) |
| OpenSSL | crates.io `openssl-src`, built by `openssl-sys` with the `vendored` feature | `openssl-src = "=300.5.5"` in `crates/hail-sip-sys/Cargo.toml` plus `Cargo.lock` |
| C runtime, `libresolv`, `libm`, `libpthread`, `libdl` | target system | OS |
| macOS frameworks: CoreFoundation, SystemConfiguration, CoreAudio, AudioToolbox | macOS SDK | Xcode / Command Line Tools |
| CMake, C compiler, Perl and make (for OpenSSL) | build host | not pinned |

OpenSSL is taken from `openssl-src` rather than from the system so that every target, including
cross-compiled `x86_64-apple-darwin` and later iOS, gets the same OpenSSL version, and so that
`openssl-sys` remains the only provider of OpenSSL symbols in the Cargo graph (`links = "openssl"`).
`OPENSSL_NO_VENDOR` is rejected by the build script. `openssl-src` is pinned exactly (`=300.5.5`),
so `cargo update` never moves it: OpenSSL security releases need a manual bump of that pin and of
the `openssl` row in `sources.tsv`.

## Build settings

- Hardening: libre and baresip are compiled with `-fstack-protector-strong`; optimised builds also
  get `-D_FORTIFY_SOURCE=2` (it needs optimisation, so debug builds omit it).
- libre and baresip use the CMake `Debug` configuration when Cargo builds with debug assertions and
  `Release` otherwise; libre's allocation statistics, used by the leak test, exist only in `Debug`.
- macOS deployment target: `MACOSX_DEPLOYMENT_TARGET` from the environment if set, otherwise the
  rustc default for the target (11.0 for `aarch64-apple-darwin`, 10.12 for `x86_64-apple-darwin`).
  The build passes it to CMake (`CMAKE_OSX_DEPLOYMENT_TARGET`) and to `cc`. `openssl-sys` runs its
  own build script and sees only the environment, so without the variable OpenSSL is compiled for
  the SDK version and the build prints a warning. The official value is set by CI and by packaging
  (slice D8) through `MACOSX_DEPLOYMENT_TARGET`.
- iOS: the same with `IPHONEOS_DEPLOYMENT_TARGET` (rustc default 10.0 for the device, 14.0 for the
  simulator; `scripts/ios-xcframework.sh` sets 15.0). CMake also gets `CMAKE_OSX_SYSROOT`
  (`iphoneos` or `iphonesimulator`, from the target ABI) and `CMAKE_OSX_ARCHITECTURES=arm64`; only
  aarch64 is supported.

### Reproducibility gaps

- The host toolchain is not pinned: CMake (4.x on macOS, 3.25 in Debian bookworm), Apple clang or
  GCC, and the macOS SDK all affect the object code. Proposal: build release artifacts only in CI
  with a pinned container image digest on Linux and a pinned Xcode version on macOS.
- Build paths: baresip is configured with `CMAKE_INSTALL_PREFIX=/nonexistent`, so its compiled-in
  `MOD_PATH` and `SHARE_PATH` point at `/nonexistent/...`, and every CMake and `cc` build here maps
  the `third_party`, OpenSSL and `OUT_DIR` prefixes with `-ffile-prefix-map`. OpenSSL itself still
  embeds its absolute `ENGINESDIR` and `MODULESDIR` from the `openssl-src` build directory.
- `Cargo.lock` pins the Rust crates, including `openssl-src`; it must be committed with the
  workspace (slice F1).

## Updating a component

1. Find the new stable tag and its commit, for example
   `gh api repos/baresip/re/releases --jq '.[0].tag_name'` and
   `gh api repos/baresip/re/git/ref/tags/<tag> --jq .object.sha` (for annotated tags follow
   `git/tags/<sha>` to the commit).
2. Download the archive for that commit and compute its SHA-256 (`shasum -a 256`). For opus use the
   release tarball and compare with `SHA256SUMS.txt` published next to it. For OpenSSL take the
   `cksum` field of the crate version in the crates.io index and also update the `openssl-src` pin in
   `crates/hail-sip-sys/Cargo.toml`.
3. Edit the row in `sources.tsv` (version, revision, URL, SHA-256, licence if it changed).
4. Run `third_party/vendor.sh <name>` and review the diff.
5. Re-check, at minimum:
   - the licence file and every new `Find*.cmake` or module dependency (no GPL, LGPL or AGPL in
     anything linked);
   - licence and copyright headers inside the tree, and the paths and line ranges in
     `embedded.tsv`;
   - `baresip/cmake/modules.cmake` and the CMake options passed by `crates/hail-sip-sys/build.rs`
     (an unknown or renamed option is ignored silently by CMake);
   - libre and baresip changelogs for changes to the C declarations mirrored in
     `crates/hail-sip-sys/src/ffi.rs` (`struct mod_export`, `struct le`, `struct tmr`,
     `struct memstat`, `enum log_level`, `enum bevent_ev`, `enum vidmode`, and the function
     signatures); `crates/hail-sip-sys/src/shim.c` fails the build when `struct tmr` no longer has
     the size and offsets that `ffi.rs` mirrors;
   - for opus, that the default build still needs no `dnn/*_data.c` file.
6. Run `scripts/gen-third-party-notices.sh` and commit `THIRD_PARTY_NOTICES.md` with the update.
7. Run `cargo test -p hail-sip-sys` on macOS (arm64), build `--target x86_64-apple-darwin`, and run
   the same test in the Linux container.

## Open items

- `webrtc_aec` (DESIGN ADR-1 and ADR-5): add webrtc-audio-processing and abseil-cpp as vendored
  sources and build them from `build.rs` (Meson and Ninja are then build requirements), or write a
  CMake build for the subset baresip uses. Either is a separate slice.

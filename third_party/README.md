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
- `opus`: the neural-network weight tables `dnn/*_data.c` (22 MB). They are compiled only with
  `OPUS_DRED` or `OPUS_OSCE`, which the build switches off explicitly.
- `libg722`: everything except `LICENSE`, `README.md`, `g722*.h`, `g722_encode.c`, `g722_decode.c`
  (Python bindings, packaging, test vectors).

## Module set

Stage 1 (DESIGN ADR-1), registered statically through baresip's generated `mod_table`:

- all targets: `opus`, `libg722`, `g711`, `srtp`, `stun`, `turn`, `ice`, `mwi`;
- macOS: `coreaudio`;
- Linux (headless CI only): no audio driver.

The build fails if baresip's generated module table differs from the requested set, and
`cargo test -p hail-sip-sys` asserts the set the running engine reports.

Excluded or deferred:

- `g722` (baresip's spandsp-based G.722): spandsp is LGPL-2.1, which the no-GPL-linking rule
  forbids. `libg722` provides the same codec under permissive terms.
- `webrtc_aec`: needs webrtc-audio-processing 1.x (BSD-3-Clause), a C++ project built with Meson
  that in turn needs abseil-cpp. Deferred; see "Open items".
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
`OPENSSL_NO_VENDOR` is rejected by the build script.

### Reproducibility gaps

- The host toolchain is not pinned: CMake (4.x on macOS, 3.25 in Debian bookworm), Apple clang or
  GCC, and the macOS SDK all affect the object code. Proposal: build release artifacts only in CI
  with a pinned container image digest on Linux and a pinned Xcode version on macOS.
- baresip compiles `MOD_PATH` and `SHARE_PATH` defaults from the CMake install prefix, which lies
  inside `OUT_DIR`, so the absolute build path ends up in the binary. Proposal: pass fixed values
  and `-ffile-prefix-map` from the build script once C4 decides how modules and shared files are
  located at run time.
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
   - `baresip/cmake/modules.cmake` and the CMake options passed by `crates/hail-sip-sys/build.rs`
     (an unknown or renamed option is ignored silently by CMake);
   - libre and baresip changelogs for changes to the C declarations mirrored in
     `crates/hail-sip-sys/src/ffi.rs` (`struct mod_export`, `struct le`, `struct memstat`,
     `enum log_level`, and the function signatures);
   - for opus, that the default build still needs no `dnn/*_data.c` file.
6. Run `scripts/gen-third-party-notices.sh` and commit `THIRD_PARTY_NOTICES.md` with the update.
7. Run `cargo test -p hail-sip-sys` on macOS (arm64), build `--target x86_64-apple-darwin`, and run
   the same test in the Linux container.

## Open items

- `webrtc_aec` (DESIGN ADR-1 and ADR-5): add webrtc-audio-processing and abseil-cpp as vendored
  sources and build them from `build.rs` (Meson and Ninja are then build requirements), or write a
  CMake build for the subset baresip uses. Either is a separate slice.

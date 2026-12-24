# Hail Android test client

Build on macOS with JDK 21, CMake, Perl, Rust with aarch64-linux-android installed, SDK platform 36, build tools 36.0.0 and NDK r27d. Set JAVA_HOME, ANDROID_HOME, ANDROID_NDK_HOME and ANDROID_USER_HOME to absolute paths. Run `bash apps/android/build.sh` from the project root. The signed APK is written to target/Hail-test.apk. The script creates a local test key under ANDROID_USER_HOME. Use this key for test builds only.

Install with `adb install -r target/Hail-test.apk` on ARM64 Android 10 or newer. Tap the line selector to add a manual SIP account. Use TLS and SRTP where available. For UDP or TCP set SRTP to off. Grant microphone access when calling. Tap the number for keyboard input. Hold C to clear.

This prototype uses foreground calling, local contacts and the first history page. No push, system call integration or managed sign-in. Passwords are in memory only. Re-enter the password in account settings after restarting the process. SIP DNS queries go through a loopback forwarder to the system resolver, so Private DNS and network changes apply. An incoming call rings and vibrates while the app is open.

Tested on the Android 15 ARM64 emulator with a loopback SIP test endpoint using UDP and PCMU. Registration, outgoing call setup, AAudio startup, hangup, history, DND and local favorites were exercised. No physical audio, external PBX, TLS interoperability or incoming call test.

## Google Play internal testing

The app targets API 36. Play uses dev.globalart.hail while GitHub test APKs use dev.globalart.hail.test.

To make a bundle by hand, run `bash apps/android/build.sh`, then `bash apps/android/bundle.sh assemble` with VERSION_CODE and BUNDLETOOL (absolute path of bundletool-all-1.18.3.jar) set, then `bash apps/android/bundle.sh sign` with UPLOAD_KEY (PKCS12 with alias upload) and UPLOAD_PASSWORD_FILE (private password file). The signed output is target/Hail.aab. Keep both signing files outside Git.

### What the workflow does

.github/workflows/google-play.yml builds on every push to main that changes apps/android, crates, third_party, Cargo.toml, Cargo.lock, rust-toolchain.toml or the workflow. Changes to only Markdown files, test_publish.py, setup-release.sh or setup-cloud.sh do not start it. Pull requests that change apps/android or the workflow, and manual runs with upload off, build and sign with a disposable key and keep no bundle. A push, or a manual run with upload on, works in environment google-play:

- No ANDROID_UPLOAD_KEY secret: nothing is built, the run stays green and says so in the job summary.
- Upload key but no GCP_PROJECT_NUMBER variable: the bundle is signed with the upload key and kept as the artifact Hail-Softphone-CODE. Nothing is published.
- Both set: the bundle is kept as that artifact and released to internal testing.

The build runs in its own job with no secrets. The upload key reaches only the job that assembles, signs and publishes, and only the step that signs. Runs never overlap while publishing.

The version code is VERSION_CODE_OFFSET (an optional variable, 0 when empty) plus 100 times the run number plus the run attempt, so every run and every re-run gets a higher code. Before uploading, publish.py checks that the code is above every code already on a Play track and stops otherwise. If the workflow file is ever renamed and its run numbers restart, set VERSION_CODE_OFFSET above the last published code. The version name is the one in AndroidManifest.xml without the -test suffix.

While Play Console lists the app as a draft, Play only takes draft releases. publish.py then creates a draft release on internal testing and says so in the job summary. Roll it out from Play Console under Test and release, Internal testing. Once the app has left the draft state, runs publish completed releases. When an API call fails, publish.py prints the error body Play sent and deletes its edit, so no edit stays open.

### First setup

1. Run `gh auth login` with an account that administers GlobalArtInc/hail. For the Google Cloud part, also run `gcloud auth login`.
2. Run `bash apps/android/setup-release.sh` on the release Mac. It creates the upload key once in ~/.hail/android-upload (PKCS12, alias upload, valid for 10000 days, random password in a file), refuses to replace an existing key, and stores ANDROID_UPLOAD_KEY and ANDROID_UPLOAD_PASSWORD in environment google-play. When gcloud is signed in, it also runs setup-cloud.sh and sets GCP_PROJECT_NUMBER. It prints the upload certificate SHA-256 fingerprint and the service account to invite. Running it again is safe.
3. Back up ~/.hail/android-upload (both files) to offline storage you control. Losing it means asking Play for an upload key reset.
4. In Play Console, enter the privacy policy URL under App content.
5. In Play Console, Users and permissions, invite hail-publisher@globalart-hail-6454828151.iam.gserviceaccount.com with the permission to release apps to testing tracks for Hail Softphone. Create the tester list on the Testers tab of internal testing.
6. Push to main, or start the workflow by hand with upload on. With the account invited, the run itself publishes the first release, which enrols the app in Play App Signing and registers the upload key. Check that the upload certificate fingerprint Play shows is the one setup-release.sh printed. If Play refuses the first bundle through the API, download the artifact Hail-Softphone-CODE from the run and upload it in Play Console under Test and release, Internal testing.

If GCP_PROJECT_NUMBER is already set before step 5 is done, Play answers 403 or 404 when the publish step opens an edit. The step then publishes nothing, keeps the signed artifact, explains what is missing in a warning and the job summary, and the run stays green. Play can take a few hours to apply the invitation. After it, push a new commit to main or start the workflow by hand with upload on. Re-running a finished run needs Re-run all jobs, because the build artifact is kept for one day only. Every new run gets a higher version code. Any other Play error fails the run.

setup-cloud.sh creates or updates the Google Cloud project, the publisher service account and the workload identity provider. The provider accepts only tokens from refs/heads/main, this workflow file, environment google-play and the push or workflow_dispatch events. Running it again updates an existing provider to that condition.

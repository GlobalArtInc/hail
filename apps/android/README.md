# Hail Android test client

Build on macOS with JDK 21, CMake, Perl, Rust with aarch64-linux-android installed, SDK platform 35, build tools 35.0.0 and NDK r27d. Set JAVA_HOME, ANDROID_HOME, ANDROID_NDK_HOME and ANDROID_USER_HOME to absolute paths. Run `bash apps/android/build.sh` from the project root. The signed APK is written to target/Hail-test.apk. The script creates a local test key under ANDROID_USER_HOME. Use this key for test builds only.

Install with `adb install -r target/Hail-test.apk` on ARM64 Android 10 or newer. Tap the line selector to add a manual SIP account. Use TLS and SRTP where available. For UDP or TCP set SRTP to off. Grant microphone access when calling. Tap the number for keyboard input. Hold C to clear.

This prototype uses foreground calling, local contacts and the first history page. No push, system call integration or managed sign-in. Passwords are in memory only. Re-enter the password in account settings after restarting the process. The SIP resolver reads network DNS servers at startup, skipping private DNS. Hostname registration may fail with private DNS or after network changes.

Tested on the Android 15 ARM64 emulator with a loopback SIP test endpoint using UDP and PCMU. Registration, outgoing call setup, AAudio startup, hangup, history, DND and local favorites were exercised. No physical audio, external PBX, TLS interoperability or incoming call test.

## Google Play internal testing

Run `bash apps/android/bundle.sh` with absolute paths for BUNDLETOOL (bundletool-all-1.18.3.jar), UPLOAD_KEY (PKCS12 with alias upload) and UPLOAD_PASSWORD_FILE (private password file). Keep both signing files outside Git and back them up securely. The signed output is target/Hail.aab. Play uses dev.globalart.hail while GitHub test APKs use dev.globalart.hail.test. Increment android:versionCode before each new Play upload.

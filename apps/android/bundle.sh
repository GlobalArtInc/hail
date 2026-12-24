set -eu
cd "$(dirname "$0")"
: "${JAVA_HOME:?}" "${BUNDLETOOL:?}"
export PATH="$JAVA_HOME/bin:$PATH"
out=$(mktemp -d)
case "${1:-}" in
assemble)
  : "${ANDROID_HOME:?}" "${VERSION_CODE:?}"
  export PATH="$ANDROID_HOME/build-tools/36.0.0:$PATH"
  jar="$ANDROID_HOME/platforms/android-36/android.jar"
  code=$VERSION_CODE
  if ! [[ "$code" =~ ^[1-9][0-9]{0,9}$ ]] || (( code > 2100000000 )); then
    echo "VERSION_CODE must be 1 to 2100000000" >&2
    exit 2
  fi
  name=$(sed -n 's/.*android:versionName="\([0-9][0-9.]*\)-test".*/\1/p' AndroidManifest.xml)
  [[ "$name" =~ ^[0-9]+(\.[0-9]+)*$ ]] || { echo "AndroidManifest.xml must carry versionName X.Y.Z-test" >&2; exit 2; }
  [ -f ../../target/Hail-test.apk ] || { echo "Run build.sh first: target/Hail-test.apk is missing" >&2; exit 2; }
  sed -e "s/android:versionCode=\"1\"/android:versionCode=\"$code\"/" -e "s/android:versionName=\"$name-test\"/android:versionName=\"$name\"/" -e 's/android:label="Hail"/android:label="Hail Softphone"/' -e 's/package="dev.globalart.hail.test"/package="dev.globalart.hail"/' AndroidManifest.xml > "$out/AndroidManifest.xml"
  aapt2 compile --dir res -o "$out/res.zip"
  aapt2 link --proto-format -I "$jar" --manifest "$out/AndroidManifest.xml" -o "$out/resources.apk" "$out/res.zip"
  mkdir -p "$out/base/manifest" "$out/base/dex" "$out/base/lib/arm64-v8a"
  unzip -q "$out/resources.apk" -d "$out/base"
  unzip -p ../../target/Hail-test.apk classes.dex > "$out/base/dex/classes.dex"
  unzip -p ../../target/Hail-test.apk lib/arm64-v8a/libhail_ffi.so > "$out/base/lib/arm64-v8a/libhail_ffi.so"
  if [ ! -s "$out/base/dex/classes.dex" ] || [ ! -s "$out/base/lib/arm64-v8a/libhail_ffi.so" ]; then
    echo "target/Hail-test.apk lacks classes.dex or libhail_ffi.so" >&2
    exit 2
  fi
  (cd "$out/base"; mv AndroidManifest.xml manifest/; zip -qr ../base.zip .)
  java -jar "$BUNDLETOOL" build-bundle --modules="$out/base.zip" --output="$out/Hail.aab"
  cp "$out/Hail.aab" ../../target/Hail-unsigned.aab
  ;;
sign)
  : "${UPLOAD_KEY:?}" "${UPLOAD_PASSWORD_FILE:?}"
  cp ../../target/Hail-unsigned.aab "$out/Hail.aab"
  jarsigner -keystore "$UPLOAD_KEY" -storepass:file "$UPLOAD_PASSWORD_FILE" "$out/Hail.aab" upload
  jarsigner -verify "$out/Hail.aab"
  java -jar "$BUNDLETOOL" validate --bundle="$out/Hail.aab"
  cp "$out/Hail.aab" ../../target/Hail.aab
  ;;
*)
  echo "Usage: bash apps/android/bundle.sh assemble|sign" >&2
  exit 2
  ;;
esac

set -eu
cd "$(dirname "$0")"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/build-tools/35.0.0:$PATH"
jar="$ANDROID_HOME/platforms/android-35/android.jar"
out=$(mktemp -d)
mkdir -p "$out/classes" "$out/lib/arm64-v8a"
bash native.sh
cp ../../target/aarch64-linux-android/release/libhail_ffi.so "$out/lib/arm64-v8a/"
"$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-strip "$out/lib/arm64-v8a/libhail_ffi.so"
aapt2 compile --dir res -o "$out/res.zip"
aapt2 link -I "$jar" --manifest AndroidManifest.xml -o "$out/base.apk" "$out/res.zip"
javac -encoding UTF-8 --release 11 -classpath "$jar" -d "$out/classes" *.java
(cd "$out"; d8 --lib "$jar" --min-api 29 classes/dev/globalart/hail/*.class; zip -q base.apk classes.dex lib/arm64-v8a/*.so)
zipalign -P 16 -f 4 "$out/base.apk" "$out/test.apk"
key="$ANDROID_USER_HOME/hail-test.jks"
mkdir -p "$ANDROID_USER_HOME"
if [ ! -f "$key" ]; then
keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias hail -dname CN=HailTest -keyalg RSA -validity 3650
fi
apksigner sign --ks "$key" --ks-pass pass:android --out ../../target/Hail-test.apk "$out/test.apk"
apksigner verify --verbose ../../target/Hail-test.apk

set -eu
cd "$(dirname "$0")"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/build-tools/35.0.0:$PATH"
: "${BUNDLETOOL:?}" "${UPLOAD_KEY:?}" "${UPLOAD_PASSWORD_FILE:?}"
out=$(mktemp -d)
jar="$ANDROID_HOME/platforms/android-35/android.jar"
bash build.sh
code=${VERSION_CODE:-1}
[[ "$code" =~ ^[1-9][0-9]{0,9}$ ]] && (( code <= 2100000000 )) || exit 2
sed -e "s/android:versionCode=\"1\"/android:versionCode=\"$code\"/" -e 's/android:label="Hail"/android:label="Hail Softphone"/' -e 's/package="dev.globalart.hail.test"/package="dev.globalart.hail"/' AndroidManifest.xml > "$out/AndroidManifest.xml"
aapt2 compile --dir res -o "$out/res.zip"
aapt2 link --proto-format -I "$jar" --manifest "$out/AndroidManifest.xml" -o "$out/resources.apk" "$out/res.zip"
mkdir -p "$out/base/manifest" "$out/base/dex"
unzip -q "$out/resources.apk" -d "$out/base"
unzip -q ../../target/Hail-test.apk classes.dex 'lib/*' -d "$out/base"
(cd "$out/base"; mv AndroidManifest.xml manifest/; mv classes.dex dex/; zip -qr ../base.zip .)
java -jar "$BUNDLETOOL" build-bundle --modules="$out/base.zip" --output="$out/Hail.aab"
jarsigner -keystore "$UPLOAD_KEY" -storepass:file "$UPLOAD_PASSWORD_FILE" "$out/Hail.aab" upload
jarsigner -verify "$out/Hail.aab"
java -jar "$BUNDLETOOL" validate --bundle="$out/Hail.aab"
cp "$out/Hail.aab" ../../target/Hail.aab

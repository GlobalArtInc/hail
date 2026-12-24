set -euo pipefail
umask 077
repo=GlobalArtInc/hail
environment=google-play
project=globalart-hail-6454828151
account=hail-publisher@$project.iam.gserviceaccount.com
here=$(cd "$(dirname "$0")" && pwd -P)
root=$(cd "$here/../.." && pwd -P)
dir=$HOME/.hail/android-upload
key=$dir/upload.p12
password=$dir/password
scratch=
trap '[ -z "$scratch" ] || rm -rf "$scratch"' EXIT

fail() {
  echo "$*" >&2
  exit 1
}

keytool=
for candidate in "${JAVA_HOME:+$JAVA_HOME/bin/keytool}" "$(command -v keytool || true)" /opt/homebrew/opt/openjdk@21/bin/keytool; do
  if [ -z "$candidate" ] || [ ! -x "$candidate" ]; then
    continue
  fi
  if [ "$candidate" = /usr/bin/keytool ] && ! /usr/libexec/java_home >/dev/null 2>&1; then
    continue
  fi
  keytool=$candidate
  break
done
[ -n "$keytool" ] || fail "No JDK keytool found. Install a JDK first: brew install openjdk@21"
command -v openssl >/dev/null || fail "openssl is missing"
command -v gh >/dev/null || fail "The GitHub CLI is missing. Install it first: brew install gh"
gh auth status --hostname github.com >/dev/null 2>&1 || fail "Run first: gh auth login"
gh api "repos/$repo/environments/$environment" --silent || fail "Environment $environment of $repo is not readable with the current gh account"
secrets=$(gh secret list --env "$environment" --repo "$repo" --json name --jq '.[].name')

mkdir -p "$dir"
chmod 700 "$dir"
real=$(cd "$dir" && pwd -P)
case "$real/" in
"$root/"*) fail "The key directory $real is inside the repository $root" ;;
esac
if outer=$(git -C "$real" rev-parse --show-toplevel 2>/dev/null); then
  fail "The key directory $real is inside the Git work tree $outer"
fi

if [ -e "$key" ]; then
  [ -s "$password" ] || fail "$key exists but $password is missing or empty. Restore it from the backup; the key is never replaced."
  echo "Using the existing upload key $key"
else
  if printf '%s\n' "$secrets" | grep -qx ANDROID_UPLOAD_KEY; then
    fail "Environment $environment already has ANDROID_UPLOAD_KEY but $key is missing. Restore $dir from the backup. To replace the upload key on purpose, delete the secret first."
  fi
  scratch=$(mktemp -d "$dir/new.XXXXXX")
  if [ ! -s "$password" ]; then
    openssl rand -hex 32 | tr -d '\n' > "$scratch/password"
    mv -f "$scratch/password" "$password"
  fi
  "$keytool" -genkeypair -noprompt -storetype PKCS12 -keystore "$scratch/upload.p12" -alias upload \
    -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Hail Softphone, O=GlobalArt" \
    -storepass:file "$password" -keypass:file "$password"
  [ ! -e "$key" ] || fail "$key appeared while the key was being made; it is left untouched"
  mv -n "$scratch/upload.p12" "$key"
  [ ! -e "$scratch/upload.p12" ] || fail "$key appeared while the key was being made; it is left untouched"
  echo "Created the upload key $key"
fi
chmod 600 "$key" "$password"
"$keytool" -list -storetype PKCS12 -keystore "$key" -alias upload -storepass:file "$password" >/dev/null \
  || fail "$key does not open with $password under the alias upload"
fingerprint=$("$keytool" -exportcert -storetype PKCS12 -keystore "$key" -alias upload -storepass:file "$password" \
  | openssl x509 -inform DER -noout -fingerprint -sha256)
fingerprint=${fingerprint#*=}

base64 < "$key" | tr -d '\n' | gh secret set ANDROID_UPLOAD_KEY --env "$environment" --repo "$repo"
gh secret set ANDROID_UPLOAD_PASSWORD --env "$environment" --repo "$repo" < "$password"

signed_in=
if command -v gcloud >/dev/null; then
  signed_in=$(gcloud auth list --filter=status:ACTIVE --format='value(account)' 2>/dev/null || true)
fi
if [ -n "$signed_in" ]; then
  echo "Setting up Google Cloud project $project as the gcloud account $signed_in"
  bash "$here/setup-cloud.sh"
  number=$(gcloud projects describe "$project" --format='value(projectNumber)')
  [[ "$number" =~ ^[1-9][0-9]*$ ]] || fail "gcloud returned no project number for $project"
  gh variable set GCP_PROJECT_NUMBER --env "$environment" --repo "$repo" --body "$number"
  cloud="Google Cloud project $project ($number) was set up as the gcloud account $signed_in.
GCP_PROJECT_NUMBER is set to $number in environment $environment. Until Play lets the service account release,
pushes to main keep the signed artifact, publish nothing and stay green with a warning."
elif command -v gcloud >/dev/null; then
  cloud="GCP_PROJECT_NUMBER is not set because gcloud has no signed-in account. Run first: gcloud auth login
Then run again: bash apps/android/setup-release.sh"
else
  cloud="GCP_PROJECT_NUMBER is not set because gcloud is missing. Run first: brew install --cask gcloud-cli && gcloud auth login
Then run again: bash apps/android/setup-release.sh"
fi

cat <<EOF

Upload key: $key
Upload certificate SHA-256: $fingerprint
Secrets ANDROID_UPLOAD_KEY and ANDROID_UPLOAD_PASSWORD are set in environment $environment of $repo.
$cloud

In Play Console, Users and permissions, invite $account
with the permission to release apps to testing tracks for Hail Softphone.

Back up $dir now (upload.p12 and password, both needed) to offline storage
you control. Without them Play has to reset the upload key before anything can be published again.
EOF

#!/usr/bin/env bash
set -euo pipefail

file="${1:?usage: notarize.sh <Hail.app, .dmg or .pkg>}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${NOTARY_API_KEY_ID:?}" "${NOTARY_API_ISSUER_ID:?}"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-notary.XXXXXX")"
trap 'rm -rf "$work"' EXIT

case "$file" in
  *.app)
    python3 "$here/release_tool.py" refuse-preview "$file"
    ditto -c -k --keepParent "$file" "$work/submission.zip"
    submission="$work/submission.zip"
    ;;
  *.dmg | *.pkg) submission="$file" ;;
  *)
    echo "notarize: cannot notarise $file" >&2
    exit 1
    ;;
esac

python3 "$here/release_tool.py" decode-secret NOTARY_API_KEY_P8 "$work/key.p8"
submitted=0
xcrun notarytool submit "$submission" --key "$work/key.p8" --key-id "$NOTARY_API_KEY_ID" \
  --issuer "$NOTARY_API_ISSUER_ID" --wait --timeout 1h --output-format json \
  > "$work/result.json" || submitted=$?
summary="$(python3 "$here/release_tool.py" notary-status "$work/result.json")"
id="${summary%% *}"
status="${summary#* }"
if [ "$submitted" -ne 0 ] || [ "$status" != Accepted ]; then
  echo "notarize: submission $id for $(basename "$file") ended as $status (exit $submitted)" >&2
  xcrun notarytool log "$id" --key "$work/key.p8" --key-id "$NOTARY_API_KEY_ID" \
    --issuer "$NOTARY_API_ISSUER_ID" "$work/log.json"
  cat "$work/log.json" >&2
  exit 1
fi
xcrun stapler staple "$file"
xcrun stapler validate "$file"
echo "notarize: $(basename "$file") accepted as $id and stapled"

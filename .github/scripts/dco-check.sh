#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
  echo "usage: dco-check.sh <git-revision-range>" >&2
  exit 2
fi

range="$1"
commits="$(git rev-list --no-merges "$range")"
failed=0
count=0

while IFS= read -r sha; do
  [ -n "$sha" ] || continue
  count=$((count + 1))
  if ! git show -s --format=%B "$sha" | grep -Eq '^Signed-off-by: .+ <[^<>[:space:]]+@[^<>[:space:]]+>[[:space:]]*$'; then
    echo "missing Signed-off-by: $(git show -s --format='%h %s' "$sha")" >&2
    failed=1
  fi
done <<< "$commits"

if [ "$failed" -ne 0 ]; then
  echo "DCO check failed: sign commits with 'git commit -s'" >&2
  exit 1
fi

echo "DCO check passed for $count commit(s)"

#!/bin/sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
skip() {
  echo "$1"
  echo "release=false" >> "$GITHUB_OUTPUT"
  exit 0
}
paths() {
  tr -d '\r' < "$1" | awk '
    /^    paths:/ { on = 1; next }
    on && /^      - / { sub(/\/\*\*$/, ""); print $2; next }
    { on = 0 }
  '
}

head=$(git rev-parse HEAD)
for name in ci mobile ios; do
  run=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$name.yml/runs?branch=main&per_page=1" \
    --jq '.workflow_runs[0] | "\(.conclusion) \(.head_sha) \(.id)"')
  if [ "${run%% *}" != success ]; then skip "$name.yml の最新の実行が通っていません。"; fi
  id=${run##* }
  tested=${run#* }
  tested=${tested%% *}
  if [ "$tested" = "$head" ]; then continue; fi
  if [ "$name" = ci ]; then skip "ci.yml がこのコミットで走っていません。"; fi
  if ! git diff --quiet "$tested" HEAD -- $(paths ".github/workflows/$name.yml"); then
    skip "$name.yml が今の中身で走っていません。"
  fi
done

last=$(sh "$here/version.sh" last)
if [ -n "$last" ] && [ "$(git rev-parse "v$last^{commit}")" = "$head" ]; then
  skip "v$last は公開済みです。"
fi
version=$(sh "$here/version.sh" next)
echo "version=$version" >> "$GITHUB_OUTPUT"
if [ "$AUTO_RELEASE" != on ]; then skip "自動の公開はオフです。オンなら v$version を公開します。"; fi
echo "v$version を公開します。"
kept=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$id/artifacts" \
  --jq '.artifacts[] | select(.name == "ios-arm64-unsigned" and (.expired | not)) | .id')
if [ -n "$kept" ]; then echo "phone=$id" >> "$GITHUB_OUTPUT"; fi
echo "release=true" >> "$GITHUB_OUTPUT"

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
  runs=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$name.yml/runs?branch=main&per_page=100" \
    --jq '.workflow_runs[] | "\(.conclusion) \(.head_sha) \(.id) \(.event) \(.display_title)"')
  read -r conclusion tested id _ <<EOF
$(printf '%s\n' "$runs" | grep -Ev ' workflow_dispatch (英語の画面|選んだテスト)$' | head -n 1)
EOF
  if [ "$conclusion" != success ]; then skip "$name.yml の全テストの最新の実行が通っていません。"; fi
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

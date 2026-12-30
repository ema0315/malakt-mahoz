#!/bin/sh
set -eu

pack() {
  version=$1
  name=$2
  case "$name" in
  windows-*) kind=zip ;;
  ios-*) kind=ipa ;;
  *) kind=tar.gz ;;
  esac
  cd dist
  archive=malakt-mahoz-early-$name.$kind
  mv "malakt-mahoz-v$version-$name.$kind" "$archive"
  if command -v sha256sum >/dev/null; then
    sum=$(sha256sum "$archive")
  else
    sum=$(shasum -a 256 "$archive")
  fi
  printf '%s  %s\n' "${sum%% *}" "$archive" > "$archive.sha256"
  cp ../packaging/minimum-os minimum-os
}
publish() {
  commit=$1
  name=$2
  tag=early-$commit
  gh release view "$tag" >/dev/null 2>&1 ||
    gh release create "$tag" --target "$commit" --prerelease --latest=false \
      --title "early-$(printf %.7s "$commit")" --notes "" ||
    gh release view "$tag" >/dev/null
  for archive in "dist/malakt-mahoz-early-$name.tar.gz" "dist/malakt-mahoz-early-$name.zip" "dist/malakt-mahoz-early-$name.ipa"; do
    if [ ! -f "$archive" ]; then continue; fi
    gh release upload "$tag" "$archive" --clobber
    gh release upload "$tag" dist/minimum-os ||
      gh release view "$tag" --json assets --jq '.assets[].name' | grep -qx minimum-os
    gh release upload "$tag" "$archive.sha256" --clobber
    return
  done
  echo "$name の配布物がありません。" >&2
  exit 1
}
again() {
  commit=$1
  name=$2
  newest=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/early.yml/runs?per_page=50" \
    --jq "[.workflow_runs[] | select(.display_title == \"アーリー版（${name}）\")][0].id")
  if [ "$newest" != "$GITHUB_RUN_ID" ]; then
    echo "新しいコミットの実行があるので、やり直しません。"
    return
  fi
  gh api -X POST "repos/$GITHUB_REPOSITORY/actions/workflows/early.yml/dispatches" \
    -f ref=main -f "inputs[os]=$name" -f "inputs[commit]=$commit"
}

case "${1:-}" in
pack) pack "$2" "$3" ;;
publish) publish "$2" "$3" ;;
again) again "$2" "$3" ;;
*)
  echo "pack、publish、again のどれかを渡してください。" >&2
  exit 2
  ;;
esac

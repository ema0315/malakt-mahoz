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
  installer=malakt-mahoz-early-$name.msi
  if [ -f "$installer" ]; then
    sum=$(sha256sum "$installer")
    printf '%s  %s\n' "${sum%% *}" "$installer" > "$installer.sha256"
  fi
  cp ../packaging/minimum-os minimum-os
}
name_tag() {
  commit=$1
  os=${2%%-*}
  here=$(cd "$(dirname "$0")" && pwd)
  version=$(sh "$here/version.sh" last)
  if [ -z "$version" ] || ! git merge-base --is-ancestor "$commit" "v$version"; then
    version=$(sh "$here/version.sh" next)
  fi
  tags=$(git ls-remote --tags origin)
  printf '%s\n' "$tags" | awk -v commit="$commit" -v prefix="v$version-$os.rc-" '
    index($2, "refs/tags/" prefix) == 1 {
      number = substr($2, length("refs/tags/" prefix) + 1) + 0
      if (number > max) max = number
      if ($1 == commit) kept = number
    }
    END { print prefix (kept ? kept : max + 1) }'
}
create() {
  gh release view "$2" >/dev/null 2>&1 ||
    gh release create "$2" --target "$1" --prerelease --latest=false \
      --title "$2" --notes "" ||
    gh release view "$2" >/dev/null
}
open() {
  commit=$1
  tag=$(name_tag "$commit" "$2")
  if create "$commit" "$tag"; then
    echo "tag=$tag" >> "$GITHUB_OUTPUT"
    return
  fi
  git fetch -q origin main
  if git diff --quiet "$commit" FETCH_HEAD -- .github/workflows; then exit 1; fi
  echo "::warning::main のワークフローが変わったので、このコミットのアーリー版は作りません。"
}
close() {
  if [ -z "$1" ]; then return; fi
  if [ "$(gh release view "$1" --json assets --jq '.assets | length')" = 0 ]; then
    gh release delete "$1" --yes --cleanup-tag
  fi
}
publish() {
  commit=$1
  name=$2
  tag=${3:-}
  if [ -z "$tag" ]; then tag=$(name_tag "$commit" "$name"); fi
  create "$commit" "$tag"
  for archive in "dist/malakt-mahoz-early-$name.tar.gz" "dist/malakt-mahoz-early-$name.zip" "dist/malakt-mahoz-early-$name.ipa"; do
    if [ ! -f "$archive" ]; then continue; fi
    gh release upload "$tag" "$archive" --clobber
    gh release upload "$tag" dist/minimum-os ||
      gh release view "$tag" --json assets --jq '.assets[].name' | grep -qx minimum-os
    gh release upload "$tag" "$archive.sha256" --clobber
    installer=dist/malakt-mahoz-early-$name.msi
    if [ -f "$installer" ]; then
      gh release upload "$tag" "$installer" "$installer.sha256" --clobber ||
        echo "::error::${installer} を載せられませんでした。"
    fi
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
    close "${3:-}"
    return
  fi
  gh api -X POST "repos/$GITHUB_REPOSITORY/actions/workflows/early.yml/dispatches" \
    -f ref=main -f "inputs[os]=$name" -f "inputs[commit]=$commit"
}

case "${1:-}" in
pack) pack "$2" "$3" ;;
open) open "$2" "$3" ;;
publish) publish "$2" "$3" "${4:-}" ;;
close) close "${2:-}" ;;
again) again "$2" "$3" "${4:-}" ;;
*)
  echo "pack、open、publish、close、again のどれかを渡してください。" >&2
  exit 2
  ;;
esac

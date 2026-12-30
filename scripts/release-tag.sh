#!/bin/sh
set -eu

exists() {
  [ -n "$(git ls-remote --tags origin "refs/tags/$1")" ]
}
forget() {
  for name in "$1" "$1.pending"; do
    if exists "$name"; then git push -q origin ":refs/tags/$name"; fi
  done
}
hold() {
  tag=v$1
  at=$(git ls-remote --tags origin "refs/tags/$tag" | cut -f1)
  if [ "$at" = "$GITHUB_SHA" ]; then return; fi
  git push -q --atomic origin "$GITHUB_SHA:refs/tags/$tag" "$GITHUB_SHA:refs/tags/$tag.pending"
}
done_with() {
  git push -q origin ":refs/tags/v$1.pending"
}
tidy() {
  held=$(git ls-remote --tags origin | sed -nE 's#^[^[:space:]]+[[:space:]]+refs/tags/(v[0-9.]+)\.pending$#\1#p')
  for tag in $held; do
    found=$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
      --jq ".[] | select(.tag_name == \"$tag\") | \"\(.draft) \(.id)\"")
    if printf '%s\n' "$found" | grep -q '^false '; then
      git push -q origin ":refs/tags/$tag.pending"
      continue
    fi
    for id in $(printf '%s\n' "$found" | sed -n 's/^true //p'); do
      gh api -X DELETE "repos/$GITHUB_REPOSITORY/releases/$id"
    done
    forget "$tag"
  done
}

case "${1:-}" in
tidy) tidy ;;
hold) hold "${2:?バージョンを渡してください}" ;;
done) done_with "${2:?バージョンを渡してください}" ;;
*)
  echo "tidy、hold、done のどれかを渡してください。" >&2
  exit 2
  ;;
esac

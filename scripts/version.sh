#!/bin/sh
set -eu

major=1
feature=機能

month() { echo "${MALAKT_MONTH:-$(TZ=JST-9 date +%Y%m)}"; }
last() {
  git ls-remote --tags origin |
    awk '
      sub(/^refs\/tags\/v/, "", $2) {
        if (sub(/\.pending$/, "", $2)) held[$2] = 1
        else seen[$2] = 1
      }
      END { for (version in seen) if (!(version in held)) print version }
    ' |
    sed -nE '/^[0-9]+\.[0-9]+\.[0-9]{8}$/p' |
    sort -t. -k3,3n | tail -n 1
}
features_since() {
  gh api -X GET --paginate "repos/$GITHUB_REPOSITORY/issues" -f state=closed -f labels="$feature" \
    -f since="$(git log -1 --format=%cI "v$1")" -f per_page=100 --jq '.[].number'
}
has_feature() {
  for number in $(git log --format=%s "v$1..HEAD" | sed -nE 's/.*\(#([0-9]+)\)$/\1/p'); do
    if printf '%s\n' "$featured" | grep -qx "$number"; then return 0; fi
  done
  return 1
}
next() {
  last=$(last)
  patch=$(month)01
  if [ -z "$last" ]; then
    echo "$major.0.$patch"
    return
  fi
  if [ "${last##*.}" -ge "$patch" ]; then patch=$((${last##*.} + 1)); fi
  featured=$(features_since "$last")
  middle=${last#*.}
  middle=${middle%%.*}
  if [ "${last%%.*}" != "$major" ]; then
    middle=0
  elif has_feature "$last"; then
    middle=$((middle + 1))
  fi
  echo "$major.$middle.$patch"
}
current() {
  if [ -n "${MALAKT_VERSION:-}" ]; then
    echo "$MALAKT_VERSION"
    return
  fi
  last=$(last)
  echo "${last:-$major.0.$(month)00}"
}
msi() {
  patch=${1##*.}
  rest=${1%.*}
  major_part=${rest%%.*}
  middle=${rest#*.}
  months=$(((patch / 10000 - 2026) * 12 + patch / 100 % 100 - 1))
  build=$((months * 100 + patch % 100))
  if [ "$major_part" -gt 255 ] || [ "$middle" -gt 255 ] || [ "$months" -lt 0 ] || [ "$build" -gt 65535 ]; then
    echo "msi のバージョンにできません: $1" >&2
    exit 1
  fi
  echo "${major_part}.${middle}.${build}"
}
write() {
  for file in Cargo.toml Cargo.lock; do
    awk -v version="$1" '
      /^\[/ { ours = $0 ~ /^\[workspace\.package\]/ }
      /^name = "malakt-/ { ours = 1 }
      ours && /^version = / { $0 = "version = \"" version "\""; ours = 0 }
      { print }
    ' "$file" > "$file.next"
    mv "$file.next" "$file"
  done
}

case "${1:-}" in
last | next | current) "$1" ;;
write) write "${2:?バージョンを渡してください}" ;;
msi) msi "${2:?バージョンを渡してください}" ;;
*)
  echo "last、next、current、write、msi のどれかを渡してください。" >&2
  exit 2
  ;;
esac

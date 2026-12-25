#!/bin/sh
set -eu

cd "$(git rev-parse --show-toplevel)"
kept=${MALAKT_VENDOR_CACHE:-$HOME/.vendor-cache}
target=${CARGO_TARGET_DIR:-target}
mkdir -p "$kept"
touch "$kept/trees"
git ls-tree HEAD vendor/ >"$kept/now"
while IFS= read -r line; do
  dir=${line#*vendor/}
  if grep -Fxq -- "$line" "$kept/trees" && git diff --quiet HEAD -- "vendor/$dir"; then
    git ls-files -z "vendor/$dir" | xargs -0 touch -h -t 200001010000
    echo "vendor/$dir は前のビルドを使います。"
  else
    rm -rf "$target"/*/build/"$dir"
    echo "vendor/$dir はビルドし直します。"
  fi
done <"$kept/now"
mv "$kept/now" "$kept/trees"

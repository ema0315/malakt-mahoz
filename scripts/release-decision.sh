#!/bin/sh
set -eu

read_version() {
  tr -d '\r' | awk '
    /^\[/ { section = $0 }
    section == "[workspace.package]" && /^version = / { gsub(/"/, "", $3); print $3 }
  '
}

version=$(read_version < Cargo.toml)
echo "version=$version" >> "$GITHUB_OUTPUT"
if [ "$EVENT" = push ] && [ "$(git show HEAD^:Cargo.toml | read_version)" = "$version" ]; then
  echo "v$version から版が変わっていません。何もしません。"
  echo "release=false" >> "$GITHUB_OUTPUT"
elif gh release view "v$version" >/dev/null 2>&1; then
  echo "v$version は公開済みです。何もしません。"
  echo "release=false" >> "$GITHUB_OUTPUT"
else
  echo "release=true" >> "$GITHUB_OUTPUT"
fi

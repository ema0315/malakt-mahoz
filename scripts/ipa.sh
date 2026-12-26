#!/bin/sh
set -eu

version=$1
app=$2

root=$(cd "$(dirname "$0")/.." && pwd)
out="${MALAKT_DIST:-$root/dist}/malakt-mahoz-v$version-ios-arm64.ipa"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/Payload" "$(dirname "$out")"
cp -R "$app" "$work/Payload/"
rm -f "$out"
(cd "$work" && zip -qryX out.zip Payload)
mv "$work/out.zip" "$out"
ls -l "$out"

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
for plist in "$work/Payload/$(basename "$app")/Info.plist" "$work/Payload/$(basename "$app")"/PlugIns/*.appex/Info.plist; do
[ -f "$plist" ] || continue
awk -v version="$version" '
  shown { sub(/<string>[^<]*<\/string>/, "<string>" shown "</string>"); shown = "" }
  /<key>CFBundleShortVersionString<\/key>/ { shown = version }
  /<key>CFBundleVersion<\/key>/ { shown = version; sub(/.*\./, "", shown) }
  { print }
' "$plist" > "$work/Info.plist"
mv "$work/Info.plist" "$plist"
done
rm -f "$out"
(cd "$work" && zip -qryX out.zip Payload)
mv "$work/out.zip" "$out"
ls -l "$out"

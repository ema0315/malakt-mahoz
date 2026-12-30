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
  shown && sub(/<string>[^<]*<\/string>/, "<string>" shown "</string>") { shown = "" }
  { print }
' "$plist" > "$work/Info.plist"
mv "$work/Info.plist" "$plist"
done
printf '%s\n' "$version" > "$work/Payload/$(basename "$app")/version"
value() {
awk -v key="<key>$2</key>" '
  at = index($0, key) { found = 1; $0 = substr($0, at) }
  found && match($0, /<string>[^<]*<\/string>/) { print substr($0, RSTART + 8, RLENGTH - 17); exit }
' "$1"
}
expect() {
  got=$(value "$1" "$2")
  if [ "$got" != "$3" ]; then
    echo "${1#"$work/"} の $2 が「${got}」です。正しい値は「${3}」です。" >&2
    exit 1
  fi
}
check() {
  plist="$1/Info.plist"
  expect "$plist" CFBundlePackageType "$2"
  case "$(value "$plist" CFBundleIdentifier)" in
    $3) ;;
    *) echo "${plist#"$work/"} の CFBundleIdentifier が違います。" >&2; exit 1 ;;
  esac
  expect "$plist" CFBundleShortVersionString "$version"
  expect "$plist" CFBundleVersion "${version##*.}"
  program=$(value "$plist" CFBundleExecutable)
  if [ -z "$program" ] || [ ! -x "$1/$program" ]; then
    echo "${plist#"$work/"} の CFBundleExecutable の実行ファイルがありません。" >&2
    exit 1
  fi
}
packed="$work/Payload/$(basename "$app")"
id=$(value "$packed/Info.plist" CFBundleIdentifier)
check "$packed" APPL '?*'
for appex in "$packed"/PlugIns/*.appex; do
  [ -d "$appex" ] || continue
  check "$appex" 'XPC!' "$id.?*"
  if [ -z "$(value "$appex/Info.plist" NSExtensionPointIdentifier)" ]; then
    echo "${appex#"$work/"} の NSExtensionPointIdentifier がありません。" >&2
    exit 1
  fi
done
rm -f "$out"
(cd "$work" && zip -qryX out.zip Payload)
mv "$work/out.zip" "$out"
ls -l "$out"

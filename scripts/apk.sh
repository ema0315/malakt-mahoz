#!/bin/sh
set -eu

version=$1
app=$2
: "${ANDROID_KEY:?}" "${ANDROID_KEY_PASSWORD:?}"

root=$(cd "$(dirname "$0")/.." && pwd)
out="${MALAKT_DIST:-$root/dist}/malakt-mahoz-v$version-android-arm64.apk"
signer="${BUILD_TOOLS:-$ANDROID_HOME/build-tools/37.0.0}/apksigner"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir -p "$(dirname "$out")"
ANDROID_KEY_PASSWORD=$(printf %s "$ANDROID_KEY_PASSWORD" | tr -d '\r\n')
export ANDROID_KEY_PASSWORD
printf %s "$ANDROID_KEY" | tr -d '\r\n' | base64 -d > "$work/key.p12"
"$signer" sign --ks "$work/key.p12" --ks-pass env:ANDROID_KEY_PASSWORD --v4-signing-enabled false --out "$work/out.apk" "$app"
"$signer" verify "$work/out.apk"
mv "$work/out.apk" "$out"
ls -l "$out"

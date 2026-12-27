#!/usr/bin/env bash
set -euo pipefail

version=$1
name=$2
binary=$3

terminal="$(dirname "$binary")/malakt"
case "$binary" in *.exe) terminal="$terminal.exe" ;; esac

root=$(cd "$(dirname "$0")/.." && pwd)
assets="$root/crates/app/assets"
dir="malakt-mahoz-v$version-$name"
out="$root/dist/$dir"

rm -rf "$out"
mkdir -p "$out"
cp "$root/README.md" "$root/LICENSE" "$out/"
cp "$assets/fonts/OFL.txt" "$out/LICENSE-LINESeedJP.txt"
cp "$assets/icons/LICENSE" "$out/LICENSE-Lucide.txt"

case "$name" in
  macos-*)
    app="$out/Malakt Mahoz.app/Contents"
    mkdir -p "$app/MacOS" "$app/Resources"
    cp "$binary" "$app/MacOS/malakt-mahoz"
    cp "$terminal" "$app/MacOS/malakt"
    cp "$assets/icon/icon.icns" "$app/Resources/icon.icns"
    cp -R "$root/packaging/"*.lproj "$app/Resources/"
    minimum=$(sed -n "s/^$name //p" "$root/packaging/minimum-os")
    sed "s/@VERSION@/$version/g; s/@MINIMUM@/${minimum:?}/" "$root/packaging/Info.plist" > "$app/Info.plist"
    if command -v codesign >/dev/null; then
      codesign --force --deep --sign - "$out/Malakt Mahoz.app"
    fi
    tar -C "$root/dist" -czf "$root/dist/$dir.tar.gz" "$dir"
    ;;
  linux-*)
    cp "$binary" "$out/malakt-mahoz"
    cp "$terminal" "$out/malakt"
    cp "$root/packaging/malakt-mahoz.desktop" "$out/malakt-mahoz.desktop"
    cp "$assets/icon/icon.png" "$out/io.github.ema0315.malakt-mahoz.png"
    cp "$root/packaging/install.sh" "$out/install.sh"
    chmod +x "$out/install.sh" "$out/malakt-mahoz" "$out/malakt"
    tar -C "$root/dist" -czf "$root/dist/$dir.tar.gz" "$dir"
    ;;
  windows-*)
    printf '%s\n' '#!/bin/sh' 'exec "$(dirname "$(readlink -f "$0")")/malakt.exe" "$@"' > "$out/malakt"
    cp "$out/malakt" "$out/malakt-mahoz"
    cp "$binary" "$out/malakt-mahoz.exe"
    cp "$terminal" "$out/malakt.exe"
    cmp "$terminal" "$out/malakt.exe"
    cp "$terminal" "$out/malakt-mahoz.com"
    [ "$(ls "$out" | grep -cx -e malakt -e malakt.exe)" = 2 ]
    (cd "$root/dist" && 7z a "$dir.zip" "$dir" >/dev/null)
    ;;
  *)
    echo "知らない名前です: $name" >&2
    exit 1
    ;;
esac

rm -rf "$out"
ls -l "$root/dist"

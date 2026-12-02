#!/bin/sh
set -eu

api=${MALAKT_MAHOZ_RELEASE_API:-https://api.github.com/repos/ema0315/malakt-mahoz/releases/latest}

fail() {
  echo "Malakt Mahoz を入れられませんでした。$1" >&2
  exit 1
}

os=$(uname -s)
arch=$(uname -m)
if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
  arch=arm64
fi
case "$os-$arch" in
  Darwin-arm64) platform=macos-aarch64 ;;
  Linux-x86_64) platform=linux-x86_64 ;;
  *) fail "$os $arch 用のアプリはありません。" ;;
esac

command -v curl >/dev/null || fail "curl が見つかりません。"
command -v tar >/dev/null || fail "tar が見つかりません。"

release=$(curl -fsSL -H 'Accept: application/vnd.github+json' "$api") \
  || fail "最新のリリースを $api から取得できませんでした。"
fields=$(printf '%s' "$release" | tr ',{}' '\n\n\n')
tag=$(printf '%s\n' "$fields" | sed -n 's/^[[:space:]]*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
[ -n "$tag" ] || fail "$api の返事に版がありません。"
version=${tag#v}
name="malakt-mahoz-v$version-$platform"
archive="$name.tar.gz"
urls=$(printf '%s\n' "$fields" | sed -n 's/^[[:space:]]*"browser_download_url"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
archive_url=$(printf '%s\n' "$urls" | grep "/$archive\$" | head -n 1 || true)
sums_url=$(printf '%s\n' "$urls" | grep '/SHA256SUMS$' | head -n 1 || true)
[ -n "$archive_url" ] || fail "$tag に $archive がありません。"
[ -n "$sums_url" ] || fail "$tag に SHA256SUMS がありません。"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

echo "$tag の $archive を取得しています。"
curl -fsSL -o "$tmp/$archive" "$archive_url" || fail "$archive_url を取得できませんでした。"
curl -fsSL -o "$tmp/SHA256SUMS" "$sums_url" || fail "$sums_url を取得できませんでした。"

expected=$(awk -v file="$archive" '{ name = $2; sub(/^\*/, "", name); if (name == file) { print $1; exit } }' "$tmp/SHA256SUMS")
[ -n "$expected" ] || fail "SHA256SUMS に $archive のハッシュがありません。"
if command -v sha256sum >/dev/null; then
  actual=$(sha256sum "$tmp/$archive" | cut -d ' ' -f 1)
else
  actual=$(shasum -a 256 "$tmp/$archive" | cut -d ' ' -f 1)
fi
[ "$actual" = "$expected" ] || fail "$archive のハッシュが SHA256SUMS と合いません。"

tar -xzf "$tmp/$archive" -C "$tmp" || fail "$archive を展開できませんでした。"
unpacked="$tmp/$name"

case "$platform" in
  macos-*)
    apps=${MALAKT_MAHOZ_APPS:-}
    if [ -z "$apps" ]; then
      if [ -w /Applications ]; then apps=/Applications; else apps="$HOME/Applications"; fi
    fi
    mkdir -p "$apps" || fail "$apps を作れませんでした。"
    app="$apps/Malakt Mahoz.app"
    incoming="$apps/.Malakt Mahoz.app.new"
    outgoing="$apps/.Malakt Mahoz.app.old"
    rm -rf "$incoming" "$outgoing" || fail "$apps の前の一時ファイルを消せませんでした。"
    mv "$unpacked/Malakt Mahoz.app" "$incoming" || fail "$apps にアプリを置けませんでした。"
    if [ -e "$app" ]; then
      mv "$app" "$outgoing" || fail "$app を入れ替えられませんでした。"
    fi
    mv "$incoming" "$app" || fail "$app を置けませんでした。"
    rm -rf "$outgoing" || fail "$outgoing を消せませんでした。"
    echo "$app に $tag を入れました。"
    ;;
  linux-*)
    bash "$unpacked/install.sh" || fail "$archive の install.sh が失敗しました。"
    echo "$tag を入れました。"
    ;;
esac

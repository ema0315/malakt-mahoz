#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin

install -Dm755 "$here/malakt-mahoz" "$bin/malakt-mahoz"
install -Dm755 "$here/malakt" "$bin/malakt"
install -Dm644 "$here/io.github.ema0315.malakt-mahoz.png" \
  "$data/icons/hicolor/256x256/apps/io.github.ema0315.malakt-mahoz.png"
install -Dm644 "$here/malakt-mahoz.desktop" \
  "$data/applications/io.github.ema0315.malakt-mahoz.desktop"
sed -i "s|^Exec=.*|Exec=$bin/malakt-mahoz|" \
  "$data/applications/io.github.ema0315.malakt-mahoz.desktop"
case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  ja | ja_*) echo "$bin/malakt-mahoz と $bin/malakt に入れました。" ;;
  *) echo "Installed $bin/malakt-mahoz and $bin/malakt." ;;
esac

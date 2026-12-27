#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin
lib=$HOME/.local/lib/malakt-mahoz
config=${XDG_CONFIG_HOME:-$HOME/.config}

install -Dm755 "$here/malakt-mahoz" "$lib/malakt-mahoz"
install -Dm755 "$here/malakt" "$lib/malakt"
mkdir -p "$bin"
ln -sfn "$lib/malakt" "$bin/malakt"
ln -sfn "$lib/malakt" "$bin/malakt-mahoz"
install -Dm644 "$here/io.github.ema0315.malakt-mahoz.png" \
  "$data/icons/hicolor/256x256/apps/io.github.ema0315.malakt-mahoz.png"
install -Dm644 "$here/malakt-mahoz.desktop" \
  "$data/applications/io.github.ema0315.malakt-mahoz.desktop"
sed -i "s|^Exec=.*|Exec=$lib/malakt-mahoz|" \
  "$data/applications/io.github.ema0315.malakt-mahoz.desktop"
for entry in "$data"/applications/*.desktop "$config"/autostart/*.desktop; do
  [ -f "$entry" ] && grep -qF "$bin/malakt-mahoz" "$entry" || continue
  sed -i "s|$bin/malakt-mahoz|$lib/malakt-mahoz|g" "$entry"
done
case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  ja | ja_*) echo "$bin/malakt-mahoz と $bin/malakt に入れました。" ;;
  *) echo "Installed $bin/malakt-mahoz and $bin/malakt." ;;
esac

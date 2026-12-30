#!/bin/sh
set -eu

sample() {
  power=$(pmset -g ps | sed -n "s/^Now drawing from '\(.*\)'.*/\1/p")
  low=$(pmset -g | awk '$1 == "lowpowermode" { print $2 }')
  heat=$(notifyutil -g com.apple.system.thermalpressurelevel | awk '{ print $2 }')
  load=$(ps -A -o user=,pcpu= | awk -v me="$(id -un)" -v cores="$(sysctl -n hw.logicalcpu)" \
    '{ all += $2 } $1 != me { others += $2 } END { idle = 100 - all / cores; print int(idle > 0 ? idle : 0), int(others) }')
  idle=${load% *}
  others=${load#* }
  echo "Mac の状態 $(date -u +%T): 空き CPU ${idle}%、ほかのユーザー ${others}%、熱 ${heat}、電源 ${power}、低電力 ${low}"
}

while :; do
  sample || true
  sleep "${MALAKT_LOAD_EVERY:-30}" >/dev/null 2>&1
done &
sampler=$!
trap 'pkill -P "$sampler" 2>/dev/null || true; kill "$sampler" 2>/dev/null || true' EXIT
"$@"

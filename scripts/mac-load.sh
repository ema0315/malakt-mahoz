#!/bin/sh
set -eu

sample() {
  power=$(pmset -g ps | sed -n "s/^Now drawing from '\(.*\)'.*/\1/p")
  low=$(pmset -g | awk '$1 == "lowpowermode" { print $2 }')
  heat=$(notifyutil -g com.apple.system.thermalpressurelevel | awk '{ print $2 }')
  idle=$(top -l 2 -s 2 -n 0 | awk '/^CPU usage:/ { idle = $7 } END { print int(idle) }')
  others=$(ps -A -o user=,pcpu= | awk -v me="$(id -un)" '$1 != me { sum += $2 } END { print int(sum) }')
  echo "Mac の状態 $(date -u +%T): 空き CPU ${idle}%、ほかのユーザー ${others}%、熱 ${heat}、電源 ${power}、低電力 ${low}"
}

while :; do
  sample || true
  sleep "${MALAKT_LOAD_EVERY:-30}" >/dev/null 2>&1
done &
sampler=$!
trap 'pkill -P "$sampler" 2>/dev/null || true; kill "$sampler" 2>/dev/null || true' EXIT
"$@"
